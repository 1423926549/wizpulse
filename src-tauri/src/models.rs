use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveInfo {
    pub letter: String,
    pub label: String,
    pub fs_type: String,
    pub drive_type: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
    pub is_ntfs: bool,
}

#[derive(Debug, Clone)]
pub struct DiskNode {
    pub id: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub allocated: u64,
    pub file_count: u32,
    pub dir_count: u32,
    pub ext: String,
    pub ext_category: u8,
    pub children: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtStat {
    pub ext: String,
    pub category: u8,
    pub category_name: String,
    pub color: String,
    pub total_size: u64,
    pub allocated_size: u64,
    pub file_count: u64,
    pub percent: f64,
}

pub struct DiskScanIndex {
    pub root_path: String,
    pub root_id: u32,
    pub engine: String,
    pub elapsed_ms: u64,
    pub total_files: u64,
    pub total_dirs: u64,
    pub total_size: u64,
    pub total_allocated: u64,
    pub nodes: Vec<DiskNode>,
    pub ext_stats: Vec<ExtStat>,
    pub fallback_reason: Option<String>,
}

impl DiskScanIndex {
    pub fn full_path(&self, id: u32) -> String {
        let idx = id as usize;
        if idx >= self.nodes.len() {
            return String::new();
        }
        if id == self.root_id {
            return self.root_path.clone();
        }
        let mut parts = Vec::new();
        let mut cur = Some(id);
        let mut guard = 0usize;
        while let Some(nid) = cur {
            if nid == self.root_id {
                break;
            }
            if guard > 512 {
                break;
            }
            guard += 1;
            let node = &self.nodes[nid as usize];
            parts.push(node.name.as_str());
            cur = node.parent;
        }
        parts.reverse();
        let mut out = self.root_path.trim_end_matches(['\\', '/']).to_string();
        if out.ends_with(':') {
            out.push('\\');
        } else if !out.ends_with('\\') && !parts.is_empty() {
            out.push('\\');
        }
        for (i, part) in parts.iter().enumerate() {
            if i > 0 && !out.ends_with('\\') {
                out.push('\\');
            }
            out.push_str(part);
        }
        out
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskNodeDto {
    pub id: u32,
    pub parent_id: Option<u32>,
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub allocated: u64,
    pub percent_of_parent: f64,
    pub percent_of_root: f64,
    pub file_count: u32,
    pub dir_count: u32,
    pub ext: String,
    pub ext_category: u8,
    pub has_children: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskChildrenPage {
    pub items: Vec<DiskNodeDto>,
    pub total_count: usize,
    pub parent_id: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskAncestorDto {
    pub id: u32,
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskScanSummary {
    pub root_path: String,
    pub root_id: u32,
    pub engine: String,
    pub elapsed_ms: u64,
    pub total_files: u64,
    pub total_dirs: u64,
    pub total_size: u64,
    pub total_allocated: u64,
    pub fallback_reason: Option<String>,
    pub is_elevated: bool,
    pub ext_stats: Vec<ExtStat>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskScanProgress {
    pub scanned_files: u64,
    pub scanned_dirs: u64,
    pub scanned_bytes: u64,
    pub elapsed_ms: u64,
    pub engine: String,
    pub phase: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FlameBar {
    pub id: u32,
    pub parent_id: Option<u32>,
    pub is_rest: bool,
    pub name: String,
    pub path: String,
    pub size: u64,
    pub depth: u8,
    pub x0: f64,
    pub x1: f64,
    pub is_dir: bool,
    pub has_children: bool,
    pub ext: String,
    pub ext_category: u8,
    pub branch: u16,
    pub file_count: u32,
    pub dir_count: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskInsight {
    pub kind: String,
    pub tag: String,
    pub title: String,
    pub hint: String,
    pub total_size: u64,
    pub count: u32,
    pub node_id: u32,
    pub sample_path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemMemoryInfo {
    pub total_phys: u64,
    pub avail_phys: u64,
    pub used_phys: u64,
    pub memory_load_percent: u32,
    pub commit_total: u64,
    pub commit_limit: u64,
    pub process_count: u32,
    pub captured_at_ms: u64,
    pub is_elevated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessMemInfo {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub exe_path: String,
    pub working_set: u64,
    pub private_bytes: u64,
    pub peak_working_set: u64,
    pub pagefile_usage: u64,
    pub paged_pool: u64,
    pub non_paged_pool: u64,
    pub delta_working_set: i64,
    pub delta_private_bytes: i64,
    pub thread_count: u32,
    pub handle_count: u32,
    pub category: String,
    pub color: String,
    pub access_denied: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessGroupInfo {
    pub group_id: String,
    pub name: String,
    pub exe_path: String,
    pub process_count: u32,
    pub pids: Vec<u32>,
    pub working_set: u64,
    pub private_bytes: u64,
    pub delta_working_set: i64,
    pub delta_private_bytes: i64,
    pub thread_count: u32,
    pub handle_count: u32,
    pub category: String,
    pub color: String,
}

#[derive(Debug, Clone)]
pub struct RamSnapshot {
    pub system: SystemMemoryInfo,
    pub processes: Vec<ProcessMemInfo>,
    pub groups: Vec<ProcessGroupInfo>,
    pub by_pid: HashMap<u32, (u64, u64)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RamSnapshotDto {
    pub system: SystemMemoryInfo,
    pub processes: Vec<ProcessMemInfo>,
    pub groups: Vec<ProcessGroupInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModuleMemInfo {
    pub name: String,
    pub path: String,
    pub base_addr: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemoryRegionInfo {
    pub base_addr: String,
    pub size: u64,
    pub region_type: String,
    pub state: String,
    pub protect: String,
    pub mapped_file: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessMemoryDetail {
    pub pid: u32,
    pub name: String,
    pub exe_path: String,
    pub working_set: u64,
    pub private_bytes: u64,
    pub private_commit: u64,
    pub image_commit: u64,
    pub mapped_commit: u64,
    pub reserved_total: u64,
    pub modules: Vec<ModuleMemInfo>,
    pub top_regions: Vec<MemoryRegionInfo>,
    pub access_denied: bool,
    pub note: Option<String>,
}
