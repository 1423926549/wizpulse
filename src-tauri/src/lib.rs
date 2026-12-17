pub mod actions;
pub mod disk;
pub mod flame;
pub mod insights;
pub mod models;
pub mod ram;

use crate::disk::drives::{is_elevated, list_drives};
use crate::models::{
    DiskAncestorDto, DiskChildrenPage, DiskInsight, DiskNodeDto, DiskScanIndex, DiskScanSummary,
    DriveInfo, FlameBar, ProcessMemoryDetail, RamSnapshot, RamSnapshotDto,
};
use parking_lot::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, State};

pub struct AppState {
    pub disk_index: RwLock<Option<DiskScanIndex>>,
    pub ram_snapshot: RwLock<Option<RamSnapshot>>,
    pub disk_cancel: Arc<AtomicBool>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            disk_index: RwLock::new(None),
            ram_snapshot: RwLock::new(None),
            disk_cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[tauri::command]
fn get_drives() -> Vec<DriveInfo> {
    list_drives()
}

#[tauri::command]
fn get_elevation_status() -> bool {
    is_elevated()
}

#[tauri::command]
async fn start_disk_scan(
    target_path: String,
    prefer_mft: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DiskScanSummary, String> {
    state.disk_cancel.store(false, Ordering::SeqCst);
    let cancel = Arc::clone(&state.disk_cancel);
    let app_clone = app.clone();

    let index = tokio::task::spawn_blocking(move || {
        disk::scan_disk(&target_path, prefer_mft, &cancel, |progress| {
            let _ = app_clone.emit("disk-scan-progress", progress);
        })
    })
    .await
    .map_err(|e| format!("扫描线程异常: {}", e))??;

    let summary = DiskScanSummary {
        root_path: index.root_path.clone(),
        root_id: index.root_id,
        engine: index.engine.clone(),
        elapsed_ms: index.elapsed_ms,
        total_files: index.total_files,
        total_dirs: index.total_dirs,
        total_size: index.total_size,
        total_allocated: index.total_allocated,
        fallback_reason: index.fallback_reason.clone(),
        is_elevated: is_elevated(),
        ext_stats: index.ext_stats.iter().take(60).cloned().collect(),
    };

    *state.disk_index.write() = Some(index);
    Ok(summary)
}

#[tauri::command]
fn cancel_disk_scan(state: State<'_, AppState>) {
    state.disk_cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn get_disk_children(
    node_id: u32,
    offset: usize,
    limit: usize,
    sort_by: String,
    sort_desc: bool,
    state: State<'_, AppState>,
) -> Result<DiskChildrenPage, String> {
    let guard = state.disk_index.read();
    let index = guard.as_ref().ok_or("尚未执行磁盘扫描")?;
    let nid = node_id as usize;
    if nid >= index.nodes.len() {
        return Err("无效的节点 ID".into());
    }

    let parent = &index.nodes[nid];
    let parent_size = parent.size.max(1);
    let root_size = index.total_size.max(1);

    let mut children_ids = parent.children.clone();
    children_ids.sort_unstable_by(|&a, &b| {
        let na = &index.nodes[a as usize];
        let nb = &index.nodes[b as usize];
        let ord = match sort_by.as_str() {
            "name" => na.name.to_lowercase().cmp(&nb.name.to_lowercase()),
            "allocated" => na.allocated.cmp(&nb.allocated),
            "files" => na.file_count.cmp(&nb.file_count),
            "dirs" => na.dir_count.cmp(&nb.dir_count),
            "ext" => na.ext.cmp(&nb.ext),
            _ => na.size.cmp(&nb.size),
        };
        if sort_desc {
            ord.reverse()
        } else {
            ord
        }
    });

    let total_count = children_ids.len();
    let items = children_ids
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|cid| to_node_dto(index, cid, parent_size, root_size))
        .collect();

    Ok(DiskChildrenPage {
        items,
        total_count,
        parent_id: node_id,
    })
}

#[tauri::command]
fn get_disk_ancestors(
    node_id: u32,
    state: State<'_, AppState>,
) -> Result<Vec<DiskAncestorDto>, String> {
    let guard = state.disk_index.read();
    let index = guard.as_ref().ok_or("尚未执行磁盘扫描")?;
    if node_id as usize >= index.nodes.len() {
        return Err("无效的节点 ID".into());
    }
    let mut chain = Vec::new();
    let mut cur = Some(node_id);
    let mut guard_cnt = 0usize;
    while let Some(nid) = cur {
        if guard_cnt > 512 {
            break;
        }
        guard_cnt += 1;
        let n = &index.nodes[nid as usize];
        chain.push(DiskAncestorDto {
            id: nid,
            name: n.name.clone(),
            path: index.full_path(nid),
        });
        if nid == index.root_id {
            break;
        }
        cur = n.parent;
    }
    chain.reverse();
    Ok(chain)
}

#[tauri::command]
fn search_disk_nodes(
    query: String,
    ext_filter: Option<String>,
    min_size: Option<u64>,
    limit: usize,
    state: State<'_, AppState>,
) -> Result<Vec<DiskNodeDto>, String> {
    let guard = state.disk_index.read();
    let index = guard.as_ref().ok_or("尚未执行磁盘扫描")?;
    let q_low = query.trim().to_ascii_lowercase();
    let ext_low = ext_filter
        .as_deref()
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let min_sz = min_size.unwrap_or(0);
    let root_size = index.total_size.max(1);

    let mut matched: Vec<u32> = index
        .nodes
        .iter()
        .filter(|n| {
            if n.id == index.root_id {
                return false;
            }
            if n.size < min_sz {
                return false;
            }
            if let Some(ref ef) = ext_low {
                if n.is_dir || (ef == "(无扩展名)" && !n.ext.is_empty()) || (ef != "(无扩展名)" && n.ext != *ef) {
                    return false;
                }
            }
            if !q_low.is_empty() && !n.name.to_ascii_lowercase().contains(&q_low) {
                return false;
            }
            true
        })
        .map(|n| n.id)
        .collect();

    matched.sort_unstable_by(|&a, &b| index.nodes[b as usize].size.cmp(&index.nodes[a as usize].size));
    matched.truncate(limit.min(500));

    Ok(matched
        .into_iter()
        .map(|cid| {
            let pid = index.nodes[cid as usize].parent.unwrap_or(index.root_id);
            let p_sz = index.nodes[pid as usize].size.max(1);
            to_node_dto(index, cid, p_sz, root_size)
        })
        .collect())
}

#[tauri::command]
fn get_disk_flame(
    node_id: u32,
    max_depth: Option<u8>,
    min_fraction: Option<f64>,
    state: State<'_, AppState>,
) -> Result<Vec<FlameBar>, String> {
    let guard = state.disk_index.read();
    let index = guard.as_ref().ok_or("尚未执行磁盘扫描")?;
    Ok(flame::compute_disk_flame(
        index,
        node_id,
        max_depth.unwrap_or(14),
        min_fraction.unwrap_or(0.0015),
        6000,
    ))
}

#[tauri::command]
fn get_disk_insights(state: State<'_, AppState>) -> Result<Vec<DiskInsight>, String> {
    let guard = state.disk_index.read();
    let Some(index) = guard.as_ref() else {
        return Ok(Vec::new());
    };
    Ok(insights::compute_disk_insights(index))
}

#[tauri::command]
async fn scan_ram(state: State<'_, AppState>) -> Result<RamSnapshotDto, String> {
    let prev = state.ram_snapshot.read().clone();
    let snap = tokio::task::spawn_blocking(move || ram::capture_ram_snapshot(prev.as_ref()))
        .await
        .map_err(|e| format!("内存扫描线程异常: {}", e))??;

    let dto = RamSnapshotDto {
        system: snap.system.clone(),
        processes: snap.processes.clone(),
        groups: snap.groups.clone(),
    };
    *state.ram_snapshot.write() = Some(snap);
    Ok(dto)
}

#[tauri::command]
async fn inspect_process_memory(
    pid: u32,
    state: State<'_, AppState>,
) -> Result<ProcessMemoryDetail, String> {
    let proc_info = state
        .ram_snapshot
        .read()
        .as_ref()
        .and_then(|s| s.processes.iter().find(|p| p.pid == pid).cloned());

    let detail = tokio::task::spawn_blocking(move || {
        ram::inspect_process_memory(pid, proc_info.as_ref())
    })
    .await
    .map_err(|e| format!("进程内存分析异常: {}", e))?;
    Ok(detail)
}

#[tauri::command]
fn open_in_explorer(path: String) -> Result<(), String> {
    actions::open_in_explorer(&path)
}

#[tauri::command]
fn move_to_recycle_bin(path: String) -> Result<(), String> {
    actions::move_to_recycle_bin(&path)
}

#[tauri::command]
fn terminate_process(pid: u32) -> Result<(), String> {
    actions::terminate_process(pid)
}

#[tauri::command]
fn relaunch_as_admin() -> Result<(), String> {
    actions::relaunch_as_admin()
}

#[tauri::command]
fn export_current_csv(mode: String, state: State<'_, AppState>) -> Result<String, String> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    if mode == "ram" {
        let guard = state.ram_snapshot.read();
        let snap = guard.as_ref().ok_or("尚未采集内存快照")?;
        let mut csv = String::from("PID,PPID,进程名称,分类,工作集(Bytes),私有内存(Bytes),峰值工作集(Bytes),线程数,句柄数,可执行文件路径\n");
        for p in &snap.processes {
            csv.push_str(&format!(
                "{},{},{},{},{},{},{},{},{},{}\n",
                p.pid,
                p.ppid,
                csv_escape(&p.name),
                csv_escape(&p.category),
                p.working_set,
                p.private_bytes,
                p.peak_working_set,
                p.thread_count,
                p.handle_count,
                csv_escape(&p.exe_path)
            ));
        }
        actions::save_csv_to_downloads(&format!("wizpulse_ram_{}.csv", ts), &csv)
    } else {
        let guard = state.disk_index.read();
        let idx = guard.as_ref().ok_or("尚未执行磁盘扫描")?;
        let mut csv = String::from("路径,名称,类型,大小(Bytes),占用空间(Bytes),文件数,目录数,扩展名\n");
        let mut sorted: Vec<u32> = (0..idx.nodes.len() as u32).collect();
        sorted.sort_unstable_by(|&a, &b| idx.nodes[b as usize].size.cmp(&idx.nodes[a as usize].size));
        for nid in sorted.into_iter().take(5000) {
            let n = &idx.nodes[nid as usize];
            csv.push_str(&format!(
                "{},{},{},{},{},{},{},{}\n",
                csv_escape(&idx.full_path(nid)),
                csv_escape(&n.name),
                if n.is_dir { "文件夹" } else { "文件" },
                n.size,
                n.allocated,
                n.file_count,
                n.dir_count,
                csv_escape(&n.ext)
            ));
        }
        actions::save_csv_to_downloads(&format!("wizpulse_disk_{}.csv", ts), &csv)
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn to_node_dto(
    index: &DiskScanIndex,
    cid: u32,
    parent_size: u64,
    root_size: u64,
) -> DiskNodeDto {
    let n = &index.nodes[cid as usize];
    DiskNodeDto {
        id: n.id,
        parent_id: n.parent,
        name: n.name.clone(),
        path: index.full_path(cid),
        is_dir: n.is_dir,
        size: n.size,
        allocated: n.allocated,
        percent_of_parent: (n.size as f64 / parent_size as f64) * 100.0,
        percent_of_root: (n.size as f64 / root_size as f64) * 100.0,
        file_count: n.file_count,
        dir_count: n.dir_count,
        ext: n.ext.clone(),
        ext_category: n.ext_category,
        has_children: !n.children.is_empty(),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            get_drives,
            get_elevation_status,
            start_disk_scan,
            cancel_disk_scan,
            get_disk_children,
            get_disk_ancestors,
            search_disk_nodes,
            get_disk_flame,
            get_disk_insights,
            scan_ram,
            inspect_process_memory,
            open_in_explorer,
            move_to_recycle_bin,
            terminate_process,
            relaunch_as_admin,
            export_current_csv,
        ])
        .run(tauri::generate_context!())
        .expect("error while running WizPulse application");
}
