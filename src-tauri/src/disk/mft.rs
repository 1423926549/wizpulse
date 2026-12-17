use crate::disk::classify_extension;
use crate::models::{DiskNode, DiskScanIndex, DiskScanProgress, ExtStat};
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, SetFilePointerEx, FILE_BEGIN, FILE_FLAG_SEQUENTIAL_SCAN,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::{FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};
use windows::Win32::System::IO::DeviceIoControl;

#[derive(Debug)]
pub enum MftError {
    AccessDenied,
    Cancelled,
    Unsupported(String),
    Io(String),
}

struct SafeHandle(HANDLE);
impl Drop for SafeHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataRun {
    pub lcn: Option<i64>, // None means sparse run
    pub clusters: u64,
}

#[derive(Default)]
struct RawRecordInfo {
    is_dir: bool,
    parent_ref: u64,
    name: String,
    name_ns: u8,
    has_name: bool,
    logical_size: u64,
    allocated_size: u64,
    base_record: u64,
}

pub fn scan_ntfs_mft<F>(
    drive_letter: char,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<DiskScanIndex, MftError>
where
    F: FnMut(DiskScanProgress),
{
    let start = Instant::now();
    let volume_path = format!("\\\\.\\{}:", drive_letter);
    let mut wide: Vec<u16> = volume_path.encode_utf16().collect();
    wide.push(0);

    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_SEQUENTIAL_SCAN,
            HANDLE::default(),
        )
    }
    .map_err(|e| {
        if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
            MftError::AccessDenied
        } else {
            MftError::Io(format!("打开卷 {} 失败: {}", volume_path, e))
        }
    })?;

    if handle == INVALID_HANDLE_VALUE {
        return Err(MftError::AccessDenied);
    }
    let _guard = SafeHandle(handle);

    let mut vol_data = NTFS_VOLUME_DATA_BUFFER::default();
    let mut bytes_returned = 0u32;
    unsafe {
        DeviceIoControl(
            handle,
            FSCTL_GET_NTFS_VOLUME_DATA,
            None,
            0,
            Some(&mut vol_data as *mut _ as *mut _),
            std::mem::size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
            Some(&mut bytes_returned),
            None,
        )
    }
    .map_err(|e| MftError::Unsupported(format!("读取 NTFS 卷信息失败: {}", e)))?;

    let sector_size = vol_data.BytesPerSector as usize;
    let cluster_size = vol_data.BytesPerCluster as u64;
    let record_size = vol_data.BytesPerFileRecordSegment as usize;
    let mft_start_lcn = vol_data.MftStartLcn;
    let mft_valid_len = vol_data.MftValidDataLength.max(0) as u64;

    if sector_size == 0 || cluster_size == 0 || record_size < 512 || mft_start_lcn < 0 {
        return Err(MftError::Unsupported("无效的 NTFS 卷几何参数".into()));
    }

    // Read MFT Record #0 ($MFT) to extract all $MFT data runs
    let mft_offset = (mft_start_lcn as u64) * cluster_size;
    let mut mft0_buf = vec![0u8; record_size.max(cluster_size as usize)];
    read_exact_at(handle, mft_offset, &mut mft0_buf[..record_size])?;

    let mut rec0 = mft0_buf[..record_size].to_vec();
    if !apply_usa_fixup(&mut rec0, sector_size) {
        return Err(MftError::Unsupported("$MFT 首记录 USA 校验失败".into()));
    }

    let mut runs = extract_mft_data_runs(&rec0)?;
    if runs.is_empty() {
        runs.push(DataRun {
            lcn: Some(mft_start_lcn),
            clusters: (mft_valid_len + cluster_size - 1) / cluster_size,
        });
    }

    let estimated_records = (mft_valid_len / record_size as u64) as usize;
    let mut records: HashMap<u64, RawRecordInfo> = HashMap::with_capacity(estimated_records.min(2_000_000));
    let mut ext_sizes: HashMap<u64, (u64, u64)> = HashMap::new();

    // 4 MiB chunk aligned to both cluster_size and record_size
    let mut chunk_size = 4 * 1024 * 1024usize;
    let align = (cluster_size as usize).max(record_size);
    chunk_size = (chunk_size / align).max(1) * align;
    let mut buf = vec![0u8; chunk_size];

    let mut total_bytes_read = 0u64;
    let mut mft_index = 0u64;
    let mut scanned_files = 0u64;
    let mut scanned_dirs = 0u64;
    let mut scanned_bytes = 0u64;
    let mut last_emit = Instant::now();

    on_progress(DiskScanProgress {
        scanned_files: 0,
        scanned_dirs: 0,
        scanned_bytes: 0,
        elapsed_ms: 0,
        engine: "NTFS MFT".into(),
        phase: "正在直读 NTFS $MFT 主文件表...".into(),
    });

    for run in runs {
        if cancel.load(Ordering::Relaxed) {
            return Err(MftError::Cancelled);
        }
        let run_bytes = run.clusters * cluster_size;
        let remaining_valid = mft_valid_len.saturating_sub(total_bytes_read);
        if remaining_valid == 0 {
            break;
        }
        let to_process = run_bytes.min(remaining_valid);
        let Some(lcn) = run.lcn else {
            // Sparse run inside $MFT
            mft_index += to_process / record_size as u64;
            total_bytes_read += to_process;
            continue;
        };

        let mut disk_pos = (lcn as u64) * cluster_size;
        let mut left = to_process;

        while left > 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err(MftError::Cancelled);
            }
            let want = (left as usize).min(buf.len());
            // Round down to record_size multiple unless final tail
            let read_len = if want >= record_size {
                (want / record_size) * record_size
            } else {
                want
            };
            if read_len == 0 {
                break;
            }
            let got = read_at(handle, disk_pos, &mut buf[..read_len])?;
            if got == 0 {
                break;
            }
            let valid_rec_bytes = (got / record_size) * record_size;
            for slice in buf[..valid_rec_bytes].chunks_exact_mut(record_size) {
                let cur_idx = mft_index;
                mft_index += 1;

                if &slice[0..4] != b"FILE" {
                    continue;
                }
                let flags = u16::from_le_bytes([slice[22], slice[23]]);
                if (flags & 0x0001) == 0 {
                    continue;
                }
                if !apply_usa_fixup(slice, sector_size) {
                    continue;
                }
                if let Some(parsed) = parse_mft_record(slice) {
                    if parsed.base_record != 0 {
                        let e = ext_sizes.entry(parsed.base_record).or_insert((0, 0));
                        e.0 = e.0.saturating_add(parsed.logical_size);
                        e.1 = e.1.saturating_add(parsed.allocated_size);
                    } else {
                        if parsed.is_dir {
                            scanned_dirs += 1;
                        } else {
                            scanned_files += 1;
                            scanned_bytes = scanned_bytes.saturating_add(parsed.logical_size);
                        }
                        records.insert(cur_idx, parsed);
                    }
                }
            }

            disk_pos += got as u64;
            left = left.saturating_sub(got as u64);
            total_bytes_read += got as u64;

            if last_emit.elapsed().as_millis() >= 90 {
                last_emit = Instant::now();
                on_progress(DiskScanProgress {
                    scanned_files,
                    scanned_dirs,
                    scanned_bytes,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    engine: "NTFS MFT".into(),
                    phase: "正在解析 MFT 文件记录...".into(),
                });
            }
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(MftError::Cancelled);
    }

    on_progress(DiskScanProgress {
        scanned_files,
        scanned_dirs,
        scanned_bytes,
        elapsed_ms: start.elapsed().as_millis() as u64,
        engine: "NTFS MFT".into(),
        phase: "正在构建目录树与统计...".into(),
    });

    // Merge extension record sizes into base records
    for (base_idx, (ext_log, ext_alloc)) in ext_sizes {
        if let Some(rec) = records.get_mut(&base_idx) {
            rec.logical_size = rec.logical_size.saturating_add(ext_log);
            rec.allocated_size = rec.allocated_size.saturating_add(ext_alloc);
        }
    }

    let root_path = format!("{}:\\", drive_letter);
    Ok(build_index_from_mft(
        root_path,
        records,
        start.elapsed().as_millis() as u64,
    ))
}

fn read_at(handle: HANDLE, offset: u64, buf: &mut [u8]) -> Result<usize, MftError> {
    unsafe {
        let mut new_pos = 0i64;
        SetFilePointerEx(handle, offset as i64, Some(&mut new_pos), FILE_BEGIN)
            .map_err(|e| MftError::Io(format!("Seek 失败: {}", e)))?;
        let mut read_bytes = 0u32;
        ReadFile(handle, Some(buf), Some(&mut read_bytes), None)
            .map_err(|e| MftError::Io(format!("ReadFile 失败: {}", e)))?;
        Ok(read_bytes as usize)
    }
}

fn read_exact_at(handle: HANDLE, offset: u64, buf: &mut [u8]) -> Result<(), MftError> {
    let n = read_at(handle, offset, buf)?;
    if n < buf.len() {
        return Err(MftError::Io("读取 $MFT 首记录数据不足".into()));
    }
    Ok(())
}

pub fn apply_usa_fixup(record: &mut [u8], sector_size: usize) -> bool {
    if record.len() < 48 || &record[0..4] != b"FILE" || sector_size < 512 {
        return false;
    }
    let usa_offset = u16::from_le_bytes([record[4], record[5]]) as usize;
    let usa_count = u16::from_le_bytes([record[6], record[7]]) as usize;
    if usa_count == 0 || usa_offset + usa_count * 2 > record.len() {
        return false;
    }
    let usn = [record[usa_offset], record[usa_offset + 1]];
    let num_sectors = usa_count - 1;
    for i in 0..num_sectors {
        let end_off = (i + 1) * sector_size;
        if end_off > record.len() {
            break;
        }
        let fix_pos = end_off - 2;
        if record[fix_pos] != usn[0] || record[fix_pos + 1] != usn[1] {
            return false;
        }
        let saved_off = usa_offset + 2 + i * 2;
        record[fix_pos] = record[saved_off];
        record[fix_pos + 1] = record[saved_off + 1];
    }
    true
}

fn extract_mft_data_runs(rec0: &[u8]) -> Result<Vec<DataRun>, MftError> {
    let first_attr = u16::from_le_bytes([rec0[20], rec0[21]]) as usize;
    let mut off = first_attr;
    while off + 16 <= rec0.len() {
        let attr_type = u32::from_le_bytes(rec0[off..off + 4].try_into().unwrap());
        if attr_type == 0xFFFF_FFFF {
            break;
        }
        let attr_len = u32::from_le_bytes(rec0[off + 4..off + 8].try_into().unwrap()) as usize;
        if attr_len < 16 || off + attr_len > rec0.len() {
            break;
        }
        let non_resident = rec0[off + 8];
        let name_len = rec0[off + 9];
        if attr_type == 0x80 && name_len == 0 && non_resident == 1 && off + 34 <= rec0.len() {
            let run_off = u16::from_le_bytes([rec0[off + 32], rec0[off + 33]]) as usize;
            if run_off < attr_len {
                return Ok(decode_data_runs(&rec0[off + run_off..off + attr_len]));
            }
        }
        off += attr_len;
    }
    Ok(Vec::new())
}

pub fn decode_data_runs(bytes: &[u8]) -> Vec<DataRun> {
    let mut runs = Vec::new();
    let mut idx = 0usize;
    let mut cur_lcn = 0i64;

    while idx < bytes.len() {
        let header = bytes[idx];
        if header == 0 {
            break;
        }
        idx += 1;
        let len_bytes = (header & 0x0F) as usize;
        let off_bytes = (header >> 4) as usize;
        if len_bytes == 0 || len_bytes > 8 || off_bytes > 8 || idx + len_bytes + off_bytes > bytes.len() {
            break;
        }
        let mut cluster_count = 0u64;
        for i in 0..len_bytes {
            cluster_count |= (bytes[idx + i] as u64) << (8 * i);
        }
        idx += len_bytes;

        if off_bytes == 0 {
            runs.push(DataRun {
                lcn: None,
                clusters: cluster_count,
            });
        } else {
            let mut delta = 0i64;
            for i in 0..off_bytes {
                delta |= (bytes[idx + i] as i64) << (8 * i);
            }
            // Sign-extend if top bit of last byte is 1
            if (bytes[idx + off_bytes - 1] & 0x80) != 0 && off_bytes < 8 {
                delta |= !0i64 << (8 * off_bytes);
            }
            idx += off_bytes;
            cur_lcn = cur_lcn.wrapping_add(delta);
            runs.push(DataRun {
                lcn: Some(cur_lcn),
                clusters: cluster_count,
            });
        }
    }
    runs
}

fn parse_mft_record(rec: &[u8]) -> Option<RawRecordInfo> {
    if rec.len() < 48 {
        return None;
    }
    let first_attr = u16::from_le_bytes([rec[20], rec[21]]) as usize;
    let flags = u16::from_le_bytes([rec[22], rec[23]]);
    let base_ref = u64::from_le_bytes(rec[32..40].try_into().ok()?) & 0x0000_FFFF_FFFF_FFFF;

    let mut info = RawRecordInfo {
        is_dir: (flags & 0x0002) != 0,
        base_record: base_ref,
        name_ns: 255,
        ..Default::default()
    };

    let mut off = first_attr;
    while off + 16 <= rec.len() {
        let attr_type = u32::from_le_bytes(rec[off..off + 4].try_into().ok()?);
        if attr_type == 0xFFFF_FFFF {
            break;
        }
        let attr_len = u32::from_le_bytes(rec[off + 4..off + 8].try_into().ok()?) as usize;
        if attr_len < 16 || off + attr_len > rec.len() {
            break;
        }
        let non_resident = rec[off + 8];
        let name_len = rec[off + 9];

        if attr_type == 0x30 && non_resident == 0 && off + 24 <= rec.len() {
            // $FILE_NAME
            let val_len = u32::from_le_bytes(rec[off + 16..off + 20].try_into().ok()?) as usize;
            let val_off = u16::from_le_bytes([rec[off + 20], rec[off + 21]]) as usize;
            if val_len >= 66 && off + val_off + val_len <= off + attr_len {
                let val = &rec[off + val_off..off + val_off + val_len];
                let parent_ref =
                    u64::from_le_bytes(val[0..8].try_into().ok()?) & 0x0000_FFFF_FFFF_FFFF;
                let fname_len = val[64] as usize;
                let ns = val[65];
                if 66 + fname_len * 2 <= val.len() {
                    // Prefer Win32 (1), POSIX (0), Win32&DOS (3) over DOS (2)
                    let should_take = !info.has_name || (info.name_ns == 2 && ns != 2);
                    if should_take {
                        let utf16: Vec<u16> = val[66..66 + fname_len * 2]
                            .chunks_exact(2)
                            .map(|c| u16::from_le_bytes([c[0], c[1]]))
                            .collect();
                        info.name = OsString::from_wide(&utf16).to_string_lossy().to_string();
                        info.parent_ref = parent_ref;
                        info.name_ns = ns;
                        info.has_name = true;
                    }
                }
            }
        } else if attr_type == 0x80 && !info.is_dir {
            // $DATA (count unnamed + named streams, avoiding continuation extents)
            if non_resident == 0 && off + 24 <= rec.len() {
                let val_len = u32::from_le_bytes(rec[off + 16..off + 20].try_into().ok()?) as u64;
                // Only add primary unnamed stream or ADS once
                if name_len == 0 || val_len > 0 {
                    info.logical_size = info.logical_size.saturating_add(val_len);
                }
            } else if non_resident == 1 && off + 56 <= rec.len() {
                let lowest_vcn = i64::from_le_bytes(rec[off + 16..off + 24].try_into().ok()?);
                if lowest_vcn == 0 {
                    let alloc_size = u64::from_le_bytes(rec[off + 40..off + 48].try_into().ok()?);
                    let data_size = u64::from_le_bytes(rec[off + 48..off + 56].try_into().ok()?);
                    info.logical_size = info.logical_size.saturating_add(data_size);
                    info.allocated_size = info.allocated_size.saturating_add(alloc_size);
                }
            }
        }

        off += attr_len;
    }

    if info.base_record == 0 && !info.has_name {
        return None;
    }
    Some(info)
}

fn build_index_from_mft(
    root_path: String,
    records: HashMap<u64, RawRecordInfo>,
    elapsed_ms: u64,
) -> DiskScanIndex {
    let mut nodes: Vec<DiskNode> = Vec::with_capacity(records.len() + 1);
    let mut mft_to_arena: HashMap<u64, u32> = HashMap::with_capacity(records.len());

    // Ensure root record #5 exists at arena index 0
    nodes.push(DiskNode {
        id: 0,
        parent: None,
        name: root_path.clone(),
        is_dir: true,
        size: 0,
        allocated: 0,
        file_count: 0,
        dir_count: 0,
        ext: String::new(),
        ext_category: 0,
        children: Vec::new(),
    });
    mft_to_arena.insert(5, 0);

    // Create arena nodes for all non-system records (skip metadata records < 16 except 5)
    let mut parent_pairs: Vec<(u32, u64)> = Vec::with_capacity(records.len());
    for (&mft_id, rec) in &records {
        if mft_id < 16 {
            continue;
        }
        if !rec.has_name || rec.name.is_empty() {
            continue;
        }
        let arena_id = nodes.len() as u32;
        let ext = if rec.is_dir {
            String::new()
        } else {
            extract_ext(&rec.name)
        };
        let (cat, _, _) = classify_extension(&ext);
        nodes.push(DiskNode {
            id: arena_id,
            parent: None,
            name: rec.name.clone(),
            is_dir: rec.is_dir,
            size: if rec.is_dir { 0 } else { rec.logical_size },
            allocated: if rec.is_dir { 0 } else { rec.allocated_size },
            file_count: if rec.is_dir { 0 } else { 1 },
            dir_count: 0,
            ext,
            ext_category: cat,
            children: Vec::new(),
        });
        mft_to_arena.insert(mft_id, arena_id);
        parent_pairs.push((arena_id, rec.parent_ref));
    }

    // Link children to parents
    for (child_id, parent_mft) in parent_pairs {
        if let Some(&parent_id) = mft_to_arena.get(&parent_mft) {
            if parent_id != child_id && nodes[parent_id as usize].is_dir {
                nodes[child_id as usize].parent = Some(parent_id);
                nodes[parent_id as usize].children.push(child_id);
            }
        }
    }

    finalize_tree(root_path, 0, nodes, "NTFS MFT".into(), elapsed_ms, None)
}

pub fn extract_ext(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.len() <= 16 => {
            ext.to_ascii_lowercase()
        }
        _ => String::new(),
    }
}

pub fn finalize_tree(
    root_path: String,
    root_id: u32,
    mut nodes: Vec<DiskNode>,
    engine: String,
    elapsed_ms: u64,
    fallback_reason: Option<String>,
) -> DiskScanIndex {
    // Iterative post-order traversal from root_id
    let mut order = Vec::with_capacity(nodes.len());
    let mut stack = Vec::with_capacity(256);
    stack.push((root_id, false));
    while let Some((nid, visited)) = stack.pop() {
        if visited {
            order.push(nid);
        } else {
            stack.push((nid, true));
            let children = &nodes[nid as usize].children;
            for &c in children {
                if nodes[c as usize].is_dir {
                    stack.push((c, false));
                } else {
                    order.push(c);
                }
            }
        }
    }

    let mut ext_map: HashMap<String, (u64, u64, u64)> = HashMap::new();
    let mut total_files = 0u64;
    let mut total_dirs = 0u64;

    for &nid in &order {
        let is_dir = nodes[nid as usize].is_dir;
        if !is_dir {
            let sz = nodes[nid as usize].size;
            let al = nodes[nid as usize].allocated;
            total_files += 1;
            let key = if nodes[nid as usize].ext.is_empty() {
                "(无扩展名)".to_string()
            } else {
                nodes[nid as usize].ext.clone()
            };
            let entry = ext_map.entry(key).or_insert((0, 0, 0));
            entry.0 = entry.0.saturating_add(sz);
            entry.1 = entry.1.saturating_add(al);
            entry.2 += 1;
        } else {
            if nid != root_id {
                total_dirs += 1;
            }
            let mut children = std::mem::take(&mut nodes[nid as usize].children);
            let mut sum_size = 0u64;
            let mut sum_alloc = 0u64;
            let mut sum_files = 0u32;
            let mut sum_dirs = 0u32;
            for &cid in &children {
                let c = &nodes[cid as usize];
                sum_size = sum_size.saturating_add(c.size);
                sum_alloc = sum_alloc.saturating_add(c.allocated);
                sum_files = sum_files.saturating_add(c.file_count);
                sum_dirs = sum_dirs.saturating_add(c.dir_count + if c.is_dir { 1 } else { 0 });
            }
            children
                .sort_unstable_by(|&a, &b| nodes[b as usize].size.cmp(&nodes[a as usize].size));
            let dir_node = &mut nodes[nid as usize];
            dir_node.size = sum_size;
            dir_node.allocated = sum_alloc;
            dir_node.file_count = sum_files;
            dir_node.dir_count = sum_dirs;
            dir_node.children = children;
        }
    }

    let total_size = nodes[root_id as usize].size;
    let total_allocated = nodes[root_id as usize].allocated;

    let mut ext_stats: Vec<ExtStat> = ext_map
        .into_iter()
        .map(|(ext, (sz, alloc, cnt))| {
            let ext_for_cat = if ext == "(无扩展名)" { "" } else { ext.as_str() };
            let (cat, cat_name, color) = classify_extension(ext_for_cat);
            let percent = if total_size > 0 {
                (sz as f64 / total_size as f64) * 100.0
            } else {
                0.0
            };
            ExtStat {
                ext,
                category: cat,
                category_name: cat_name.to_string(),
                color: color.to_string(),
                total_size: sz,
                allocated_size: alloc,
                file_count: cnt,
                percent,
            }
        })
        .collect();

    ext_stats.sort_unstable_by(|a, b| b.total_size.cmp(&a.total_size));

    DiskScanIndex {
        root_path,
        root_id,
        engine,
        elapsed_ms,
        total_files,
        total_dirs,
        total_size,
        total_allocated,
        nodes,
        ext_stats,
        fallback_reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_data_runs_multi_and_negative_offset() {
        // Run 1: header=0x31 -> len 1 byte (0x10=16), off 3 bytes (+0x040000 = 262144)
        // Run 2: header=0x11 -> len 1 byte (0x08=8), off 1 byte (0xF0 = -16) -> 262144 - 16 = 262128
        // Run 3: header=0x01 -> len 1 byte (0x04=4), off 0 bytes (sparse)
        // End: 0x00
        let raw = [0x31, 0x10, 0x00, 0x00, 0x04, 0x11, 0x08, 0xF0, 0x01, 0x04, 0x00];
        let runs = decode_data_runs(&raw);
        assert_eq!(runs.len(), 3);
        assert_eq!(
            runs[0],
            DataRun {
                lcn: Some(262144),
                clusters: 16
            }
        );
        assert_eq!(
            runs[1],
            DataRun {
                lcn: Some(262128),
                clusters: 8
            }
        );
        assert_eq!(
            runs[2],
            DataRun {
                lcn: None,
                clusters: 4
            }
        );
    }

    #[test]
    fn test_apply_usa_fixup() {
        let mut rec = vec![0u8; 1024];
        rec[0..4].copy_from_slice(b"FILE");
        // usa_offset = 48, usa_count = 3 (usn + 2 sectors)
        rec[4..6].copy_from_slice(&48u16.to_le_bytes());
        rec[6..8].copy_from_slice(&3u16.to_le_bytes());
        // USN = [0xAA, 0x55]
        rec[48..50].copy_from_slice(&[0xAA, 0x55]);
        // Saved words for sector 0 and sector 1
        rec[50..52].copy_from_slice(&[0x12, 0x34]);
        rec[52..54].copy_from_slice(&[0x56, 0x78]);
        // Put USN at end of sector 0 (510..512) and sector 1 (1022..1024)
        rec[510..512].copy_from_slice(&[0xAA, 0x55]);
        rec[1022..1024].copy_from_slice(&[0xAA, 0x55]);

        assert!(apply_usa_fixup(&mut rec, 512));
        assert_eq!(&rec[510..512], &[0x12, 0x34]);
        assert_eq!(&rec[1022..1024], &[0x56, 0x78]);
    }

    #[test]
    fn test_parse_mft_record_prefers_win32_name_and_reads_resident_data() {
        let mut rec = vec![0u8; 1024];
        rec[0..4].copy_from_slice(b"FILE");
        rec[20..22].copy_from_slice(&56u16.to_le_bytes()); // first_attr = 56
        rec[22..24].copy_from_slice(&0x0001u16.to_le_bytes()); // in-use file

        let mut off = 56;
        // Attr 1: $FILE_NAME DOS namespace (ns=2) "SHORT~1.TXT"
        let dos_name: Vec<u16> = "SHORT~1.TXT".encode_utf16().collect();
        let val1_len = 66 + dos_name.len() * 2;
        let attr1_len = ((24 + val1_len + 7) / 8) * 8;
        rec[off..off + 4].copy_from_slice(&0x30u32.to_le_bytes());
        rec[off + 4..off + 8].copy_from_slice(&(attr1_len as u32).to_le_bytes());
        rec[off + 8] = 0;
        rec[off + 16..off + 20].copy_from_slice(&(val1_len as u32).to_le_bytes());
        rec[off + 20..off + 22].copy_from_slice(&24u16.to_le_bytes());
        rec[off + 24..off + 32].copy_from_slice(&5u64.to_le_bytes()); // parent = 5
        rec[off + 24 + 64] = dos_name.len() as u8;
        rec[off + 24 + 65] = 2; // DOS namespace
        for (i, ch) in dos_name.iter().enumerate() {
            rec[off + 24 + 66 + i * 2..off + 24 + 68 + i * 2].copy_from_slice(&ch.to_le_bytes());
        }
        off += attr1_len;

        // Attr 2: $FILE_NAME Win32 namespace (ns=1) "LongDocument.txt"
        let win_name: Vec<u16> = "LongDocument.txt".encode_utf16().collect();
        let val2_len = 66 + win_name.len() * 2;
        let attr2_len = ((24 + val2_len + 7) / 8) * 8;
        rec[off..off + 4].copy_from_slice(&0x30u32.to_le_bytes());
        rec[off + 4..off + 8].copy_from_slice(&(attr2_len as u32).to_le_bytes());
        rec[off + 8] = 0;
        rec[off + 16..off + 20].copy_from_slice(&(val2_len as u32).to_le_bytes());
        rec[off + 20..off + 22].copy_from_slice(&24u16.to_le_bytes());
        rec[off + 24..off + 32].copy_from_slice(&5u64.to_le_bytes());
        rec[off + 24 + 64] = win_name.len() as u8;
        rec[off + 24 + 65] = 1; // Win32
        for (i, ch) in win_name.iter().enumerate() {
            rec[off + 24 + 66 + i * 2..off + 24 + 68 + i * 2].copy_from_slice(&ch.to_le_bytes());
        }
        off += attr2_len;

        // Attr 3: Resident $DATA (128 bytes)
        rec[off..off + 4].copy_from_slice(&0x80u32.to_le_bytes());
        rec[off + 4..off + 8].copy_from_slice(&32u32.to_le_bytes());
        rec[off + 8] = 0;
        rec[off + 16..off + 20].copy_from_slice(&128u32.to_le_bytes());
        off += 32;
        rec[off..off + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());

        let parsed = parse_mft_record(&rec).expect("should parse record");
        assert_eq!(parsed.name, "LongDocument.txt");
        assert_eq!(parsed.parent_ref, 5);
        assert_eq!(parsed.logical_size, 128);
        assert!(!parsed.is_dir);
    }

    #[test]
    fn test_build_index_aggregation() {
        let mut records = HashMap::new();
        records.insert(
            20,
            RawRecordInfo {
                is_dir: true,
                parent_ref: 5,
                name: "Videos".into(),
                name_ns: 1,
                has_name: true,
                ..Default::default()
            },
        );
        records.insert(
            21,
            RawRecordInfo {
                is_dir: false,
                parent_ref: 20,
                name: "clip.mp4".into(),
                name_ns: 1,
                has_name: true,
                logical_size: 5000,
                allocated_size: 8192,
                base_record: 0,
            },
        );
        records.insert(
            22,
            RawRecordInfo {
                is_dir: false,
                parent_ref: 5,
                name: "readme.md".into(),
                name_ns: 1,
                has_name: true,
                logical_size: 1000,
                allocated_size: 4096,
                base_record: 0,
            },
        );

        let idx = build_index_from_mft("C:\\".into(), records, 12);
        assert_eq!(idx.total_size, 6000);
        assert_eq!(idx.total_allocated, 12288);
        assert_eq!(idx.total_files, 2);
        assert_eq!(idx.total_dirs, 1);
        let root_children = &idx.nodes[0].children;
        assert_eq!(idx.nodes[root_children[0] as usize].name, "Videos");
        assert_eq!(idx.nodes[root_children[1] as usize].name, "readme.md");
    }
}
