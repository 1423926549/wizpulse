use crate::disk::classify_extension;
use crate::disk::drives::{get_volume_cluster_size, utf16_z_to_string};
use crate::disk::mft::{extract_ext, finalize_tree};
use crate::models::{DiskNode, DiskScanIndex, DiskScanProgress};
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FIND_FIRST_EX_LARGE_FETCH,
    WIN32_FIND_DATAW,
};

struct LocalEntry {
    name: String,
    is_dir: bool,
    size: u64,
    allocated: u64,
    children: Vec<LocalEntry>,
}

struct FindHandle(HANDLE);
impl Drop for FindHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = FindClose(self.0);
            }
        }
    }
}

pub fn scan_directory_parallel<F>(
    target_path: &str,
    fallback_reason: Option<String>,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<DiskScanIndex, String>
where
    F: FnMut(DiskScanProgress) + Send,
{
    let start = Instant::now();
    let norm_root = normalize_target(target_path);
    let cluster_size = get_volume_cluster_size(&norm_root).max(512);

    let files_counter = Arc::new(AtomicU64::new(0));
    let dirs_counter = Arc::new(AtomicU64::new(0));
    let bytes_counter = Arc::new(AtomicU64::new(0));

    let done_flag = Arc::new(AtomicBool::new(false));
    let progress_cb = Arc::new(Mutex::new(&mut on_progress));

    // Spawn lightweight progress reporter on scoped thread
    let root_entry = std::thread::scope(|s| {
        let f_cnt = Arc::clone(&files_counter);
        let d_cnt = Arc::clone(&dirs_counter);
        let b_cnt = Arc::clone(&bytes_counter);
        let done = Arc::clone(&done_flag);
        let cb_ref = Arc::clone(&progress_cb);

        s.spawn(move || {
            while !done.load(Ordering::Relaxed) {
                if let Ok(mut cb) = cb_ref.lock() {
                    cb(DiskScanProgress {
                        scanned_files: f_cnt.load(Ordering::Relaxed),
                        scanned_dirs: d_cnt.load(Ordering::Relaxed),
                        scanned_bytes: b_cnt.load(Ordering::Relaxed),
                        elapsed_ms: start.elapsed().as_millis() as u64,
                        engine: "多线程目录".into(),
                        phase: "正在并行枚举目录与文件...".into(),
                    });
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });

        let res = walk_dir(
            &norm_root,
            cluster_size,
            cancel,
            &files_counter,
            &dirs_counter,
            &bytes_counter,
        );
        done_flag.store(true, Ordering::Relaxed);
        res
    });

    if cancel.load(Ordering::Relaxed) {
        return Err("扫描已取消".into());
    }

    on_progress(DiskScanProgress {
        scanned_files: files_counter.load(Ordering::Relaxed),
        scanned_dirs: dirs_counter.load(Ordering::Relaxed),
        scanned_bytes: bytes_counter.load(Ordering::Relaxed),
        elapsed_ms: start.elapsed().as_millis() as u64,
        engine: "多线程目录".into(),
        phase: "正在整理目录树...".into(),
    });

    let mut nodes = Vec::new();
    flatten_entry(norm_root.clone(), None, root_entry, &mut nodes);

    Ok(finalize_tree(
        norm_root,
        0,
        nodes,
        "多线程目录".into(),
        start.elapsed().as_millis() as u64,
        fallback_reason,
    ))
}

fn walk_dir(
    dir_path: &str,
    cluster_size: u64,
    cancel: &AtomicBool,
    files_cnt: &AtomicU64,
    dirs_cnt: &AtomicU64,
    bytes_cnt: &AtomicU64,
) -> LocalEntry {
    if cancel.load(Ordering::Relaxed) {
        return LocalEntry {
            name: String::new(),
            is_dir: true,
            size: 0,
            allocated: 0,
            children: Vec::new(),
        };
    }

    let search_pattern = make_win32_search_pattern(dir_path);
    let mut wide: Vec<u16> = search_pattern.encode_utf16().collect();
    wide.push(0);

    let mut find_data = WIN32_FIND_DATAW::default();
    let handle = unsafe {
        FindFirstFileExW(
            PCWSTR(wide.as_ptr()),
            FindExInfoBasic,
            &mut find_data as *mut _ as *mut _,
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };

    let Ok(h) = handle else {
        return LocalEntry {
            name: dir_path.to_string(),
            is_dir: true,
            size: 0,
            allocated: 0,
            children: Vec::new(),
        };
    };
    let _guard = FindHandle(h);

    let mut subdirs: Vec<(String, String)> = Vec::new();
    let mut files: Vec<LocalEntry> = Vec::new();
    let mut local_files = 0u64;
    let mut local_bytes = 0u64;

    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let name = utf16_z_to_string(&find_data.cFileName);
        if name != "." && name != ".." {
            let attrs = find_data.dwFileAttributes;
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;

            if is_dir {
                // Skip symlinks/junctions to prevent infinite loops or double counting
                if !is_reparse {
                    let full = join_path(dir_path, &name);
                    subdirs.push((name, full));
                }
            } else {
                let size = ((find_data.nFileSizeHigh as u64) << 32)
                    | (find_data.nFileSizeLow as u64);
                let allocated = if size == 0 {
                    0
                } else {
                    ((size + cluster_size - 1) / cluster_size) * cluster_size
                };
                local_files += 1;
                local_bytes = local_bytes.saturating_add(size);
                files.push(LocalEntry {
                    name,
                    is_dir: false,
                    size,
                    allocated,
                    children: Vec::new(),
                });
            }
        }

        let has_next = unsafe { FindNextFileW(h, &mut find_data).is_ok() };
        if !has_next {
            break;
        }
    }

    if local_files > 0 {
        files_cnt.fetch_add(local_files, Ordering::Relaxed);
        bytes_cnt.fetch_add(local_bytes, Ordering::Relaxed);
    }
    if !subdirs.is_empty() {
        dirs_cnt.fetch_add(subdirs.len() as u64, Ordering::Relaxed);
    }

    let sub_entries: Vec<LocalEntry> = if subdirs.len() > 1 {
        subdirs
            .into_par_iter()
            .map(|(name, full)| {
                let mut child =
                    walk_dir(&full, cluster_size, cancel, files_cnt, dirs_cnt, bytes_cnt);
                child.name = name;
                child
            })
            .collect()
    } else {
        subdirs
            .into_iter()
            .map(|(name, full)| {
                let mut child =
                    walk_dir(&full, cluster_size, cancel, files_cnt, dirs_cnt, bytes_cnt);
                child.name = name;
                child
            })
            .collect()
    };

    files.extend(sub_entries);

    LocalEntry {
        name: dir_path.to_string(),
        is_dir: true,
        size: 0,
        allocated: 0,
        children: files,
    }
}

fn flatten_entry(
    name: String,
    parent: Option<u32>,
    entry: LocalEntry,
    nodes: &mut Vec<DiskNode>,
) -> u32 {
    let id = nodes.len() as u32;
    let ext = if entry.is_dir {
        String::new()
    } else {
        extract_ext(&name)
    };
    let (cat, _, _) = classify_extension(&ext);
    nodes.push(DiskNode {
        id,
        parent,
        name,
        is_dir: entry.is_dir,
        size: entry.size,
        allocated: entry.allocated,
        file_count: if entry.is_dir { 0 } else { 1 },
        dir_count: 0,
        ext,
        ext_category: cat,
        children: Vec::new(),
    });

    if !entry.children.is_empty() {
        let mut child_ids = Vec::with_capacity(entry.children.len());
        for c in entry.children {
            let cname = c.name.clone();
            let cid = flatten_entry(cname, Some(id), c, nodes);
            child_ids.push(cid);
        }
        nodes[id as usize].children = child_ids;
    }
    id
}

fn normalize_target(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
        format!("{}\\", trimmed.to_ascii_uppercase())
    } else if trimmed.len() == 3 && trimmed.as_bytes()[1] == b':' {
        format!("{}:\\", (trimmed.as_bytes()[0] as char).to_ascii_uppercase())
    } else {
        trimmed.trim_end_matches(['\\', '/']).to_string()
    }
}

fn join_path(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') {
        format!("{}{}", dir, name)
    } else {
        format!("{}\\{}", dir, name)
    }
}

fn make_win32_search_pattern(dir: &str) -> String {
    let clean = dir.trim_start_matches("\\\\?\\");
    let joined = join_path(clean, "*");
    if joined.starts_with("\\\\") {
        joined
    } else {
        format!("\\\\?\\{}", joined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_scan_directory_parallel_temp_tree() {
        let tmp = std::env::temp_dir().join(format!("wizpulse_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("sub")).unwrap();
        fs::write(tmp.join("a.txt"), vec![1u8; 1200]).unwrap();
        fs::write(tmp.join("sub").join("b.bin"), vec![2u8; 3400]).unwrap();

        let cancel = AtomicBool::new(false);
        let idx = scan_directory_parallel(tmp.to_str().unwrap(), None, &cancel, |_| {}).unwrap();
        assert_eq!(idx.total_size, 4600);
        assert_eq!(idx.total_files, 2);
        assert_eq!(idx.total_dirs, 1);
        assert_eq!(idx.ext_stats.len(), 2);

        let _ = fs::remove_dir_all(&tmp);
    }
}
