use crate::disk::drives::{is_elevated, utf16_z_to_string};
use crate::models::{
    MemoryRegionInfo, ModuleMemInfo, ProcessGroupInfo, ProcessMemInfo, ProcessMemoryDetail,
    RamSnapshot, SystemMemoryInfo,
};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::Once;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_DEBUG_NAME,
    SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Memory::{
    VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_IMAGE, MEM_MAPPED, MEM_PRIVATE,
    MEM_RESERVE, PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY,
    PAGE_GUARD, PAGE_NOACCESS, PAGE_NOCACHE, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOMBINE,
    PAGE_WRITECOPY,
};
use windows::Win32::System::ProcessStatus::{
    GetPerformanceInfo, K32EnumProcessModulesEx, K32GetMappedFileNameW, K32GetModuleFileNameExW,
    K32GetModuleInformation, K32GetProcessMemoryInfo, LIST_MODULES_ALL, MODULEINFO,
    PERFORMANCE_INFORMATION, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessHandleCount, OpenProcess, OpenProcessToken,
    QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

static DEBUG_PRIV_INIT: Once = Once::new();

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

pub fn enable_debug_privilege_once() {
    DEBUG_PRIV_INIT.call_once(|| unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return;
        }
        let _guard = SafeHandle(token);
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(None, SE_DEBUG_NAME, &mut luid).is_err() {
            return;
        }
        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let _ = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None);
    });
}

pub fn capture_ram_snapshot(prev: Option<&RamSnapshot>) -> Result<RamSnapshot, String> {
    enable_debug_privilege_once();

    let mut mem_status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut mem_status) }
        .map_err(|e| format!("获取系统内存状态失败: {}", e))?;

    let mut perf_info = PERFORMANCE_INFORMATION {
        cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    let perf_ok = unsafe {
        GetPerformanceInfo(&mut perf_info, std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32)
            .is_ok()
    };

    let page_size = if perf_ok && perf_info.PageSize > 0 {
        perf_info.PageSize as u64
    } else {
        4096
    };
    let commit_total = if perf_ok {
        (perf_info.CommitTotal as u64).saturating_mul(page_size)
    } else {
        mem_status
            .ullTotalPageFile
            .saturating_sub(mem_status.ullAvailPageFile)
    };
    let commit_limit = if perf_ok {
        (perf_info.CommitLimit as u64).saturating_mul(page_size)
    } else {
        mem_status.ullTotalPageFile
    };

    let raw_procs = enumerate_toolhelp_processes()?;
    let prev_map = prev.map(|p| &p.by_pid);

    let mut processes: Vec<ProcessMemInfo> = raw_procs
        .into_par_iter()
        .map(|(pid, ppid, name, threads)| {
            let (
                exe_path,
                working_set,
                private_bytes,
                peak_working_set,
                pagefile_usage,
                paged_pool,
                non_paged_pool,
                handle_count,
                access_denied,
            ) = query_process_metrics(pid);

            let (prev_ws, prev_priv) = prev_map
                .and_then(|m| m.get(&pid).copied())
                .unwrap_or((working_set, private_bytes));

            let delta_ws = working_set as i64 - prev_ws as i64;
            let delta_priv = private_bytes as i64 - prev_priv as i64;
            let (category, color) = classify_process(&name, &exe_path);

            ProcessMemInfo {
                pid,
                ppid,
                name,
                exe_path,
                working_set,
                private_bytes,
                peak_working_set,
                pagefile_usage,
                paged_pool,
                non_paged_pool,
                delta_working_set: delta_ws,
                delta_private_bytes: delta_priv,
                thread_count: threads,
                handle_count,
                category: category.to_string(),
                color: color.to_string(),
                access_denied,
            }
        })
        .collect();

    processes.sort_unstable_by(|a, b| b.working_set.cmp(&a.working_set));

    let mut by_pid = HashMap::with_capacity(processes.len());
    let mut group_map: HashMap<String, ProcessGroupInfo> = HashMap::new();

    for p in &processes {
        by_pid.insert(p.pid, (p.working_set, p.private_bytes));
        let gid = p.name.to_ascii_lowercase();
        let entry = group_map.entry(gid.clone()).or_insert_with(|| ProcessGroupInfo {
            group_id: gid,
            name: p.name.clone(),
            exe_path: p.exe_path.clone(),
            process_count: 0,
            pids: Vec::new(),
            working_set: 0,
            private_bytes: 0,
            delta_working_set: 0,
            delta_private_bytes: 0,
            thread_count: 0,
            handle_count: 0,
            category: p.category.clone(),
            color: p.color.clone(),
        });
        entry.process_count += 1;
        entry.pids.push(p.pid);
        entry.working_set = entry.working_set.saturating_add(p.working_set);
        entry.private_bytes = entry.private_bytes.saturating_add(p.private_bytes);
        entry.delta_working_set += p.delta_working_set;
        entry.delta_private_bytes += p.delta_private_bytes;
        entry.thread_count = entry.thread_count.saturating_add(p.thread_count);
        entry.handle_count = entry.handle_count.saturating_add(p.handle_count);
        if entry.exe_path.is_empty() && !p.exe_path.is_empty() {
            entry.exe_path = p.exe_path.clone();
        }
    }

    let mut groups: Vec<ProcessGroupInfo> = group_map.into_values().collect();
    groups.sort_unstable_by(|a, b| b.working_set.cmp(&a.working_set));

    let captured_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let system = SystemMemoryInfo {
        total_phys: mem_status.ullTotalPhys,
        avail_phys: mem_status.ullAvailPhys,
        used_phys: mem_status.ullTotalPhys.saturating_sub(mem_status.ullAvailPhys),
        memory_load_percent: mem_status.dwMemoryLoad,
        commit_total,
        commit_limit,
        process_count: processes.len() as u32,
        captured_at_ms,
        is_elevated: is_elevated(),
    };

    Ok(RamSnapshot {
        system,
        processes,
        groups,
        by_pid,
    })
}

fn enumerate_toolhelp_processes() -> Result<Vec<(u32, u32, String, u32)>, String> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
            .map_err(|e| format!("创建进程快照失败: {}", e))?;
        let _guard = SafeHandle(snap);

        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut pe).is_err() {
            return Err("读取首个进程条目失败".into());
        }

        let mut out = Vec::with_capacity(320);
        loop {
            let name = utf16_z_to_string(&pe.szExeFile);
            out.push((
                pe.th32ProcessID,
                pe.th32ParentProcessID,
                if name.is_empty() {
                    format!("PID {}", pe.th32ProcessID)
                } else {
                    name
                },
                pe.cntThreads,
            ));
            if Process32NextW(snap, &mut pe).is_err() {
                break;
            }
        }
        Ok(out)
    }
}

fn query_process_metrics(pid: u32) -> (String, u64, u64, u64, u64, u64, u64, u32, bool) {
    if pid == 0 || pid == 4 {
        let name = if pid == 0 {
            "System Idle Process"
        } else {
            "System"
        };
        return (name.into(), 0, 0, 0, 0, 0, 0, 0, true);
    }

    unsafe {
        let handle = match OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) {
            Ok(h) => h,
            Err(_) => {
                match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                    Ok(h) => h,
                    Err(_) => return (String::new(), 0, 0, 0, 0, 0, 0, 0, true),
                }
            }
        };
        let _guard = SafeHandle(handle);

        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        let mem_ok = K32GetProcessMemoryInfo(
            handle,
            &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        )
        .as_bool();

        let mut path_buf = vec![0u16; 512];
        let mut len = path_buf.len() as u32;
        let path_ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(path_buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let exe_path = if path_ok && len > 0 {
            utf16_z_to_string(&path_buf[..len as usize])
        } else {
            String::new()
        };

        let mut handles = 0u32;
        let _ = GetProcessHandleCount(handle, &mut handles);

        if mem_ok {
            (
                exe_path,
                pmc.WorkingSetSize as u64,
                pmc.PrivateUsage as u64,
                pmc.PeakWorkingSetSize as u64,
                pmc.PagefileUsage as u64,
                pmc.QuotaPagedPoolUsage as u64,
                pmc.QuotaNonPagedPoolUsage as u64,
                handles,
                false,
            )
        } else {
            (exe_path, 0, 0, 0, 0, 0, 0, handles, true)
        }
    }
}

pub fn inspect_process_memory(pid: u32, fallback_info: Option<&ProcessMemInfo>) -> ProcessMemoryDetail {
    enable_debug_privilege_once();
    let base_name = fallback_info
        .map(|p| p.name.clone())
        .unwrap_or_else(|| format!("PID {}", pid));
    let base_exe = fallback_info
        .map(|p| p.exe_path.clone())
        .unwrap_or_default();
    let ws = fallback_info.map(|p| p.working_set).unwrap_or(0);
    let priv_bytes = fallback_info.map(|p| p.private_bytes).unwrap_or(0);

    if pid == 0 || pid == 4 {
        return ProcessMemoryDetail {
            pid,
            name: base_name,
            exe_path: base_exe,
            working_set: ws,
            private_bytes: priv_bytes,
            private_commit: 0,
            image_commit: 0,
            mapped_commit: 0,
            reserved_total: 0,
            modules: Vec::new(),
            top_regions: Vec::new(),
            access_denied: true,
            note: Some("内核受保护进程无法直接枚举用户态虚拟地址空间".into()),
        };
    }

    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) else {
            return ProcessMemoryDetail {
                pid,
                name: base_name,
                exe_path: base_exe,
                working_set: ws,
                private_bytes: priv_bytes,
                private_commit: 0,
                image_commit: 0,
                mapped_commit: 0,
                reserved_total: 0,
                modules: Vec::new(),
                top_regions: Vec::new(),
                access_denied: true,
                note: Some("权限不足（需要管理员权限，或目标为受保护/PPL系统进程）".into()),
            };
        };
        let _guard = SafeHandle(handle);

        let modules = enumerate_modules(handle);
        let (private_commit, image_commit, mapped_commit, reserved_total, top_regions) =
            scan_virtual_regions(handle);

        ProcessMemoryDetail {
            pid,
            name: base_name,
            exe_path: base_exe,
            working_set: ws,
            private_bytes: priv_bytes,
            private_commit,
            image_commit,
            mapped_commit,
            reserved_total,
            modules,
            top_regions,
            access_denied: false,
            note: None,
        }
    }
}

unsafe fn enumerate_modules(handle: HANDLE) -> Vec<ModuleMemInfo> {
    let mut mod_handles = vec![HMODULE::default(); 512];
    let mut needed = 0u32;
    let ok = K32EnumProcessModulesEx(
        handle,
        mod_handles.as_mut_ptr(),
        (mod_handles.len() * std::mem::size_of::<HMODULE>()) as u32,
        &mut needed,
        LIST_MODULES_ALL.0,
    )
    .as_bool();
    if !ok {
        return Vec::new();
    }
    let count = (needed as usize / std::mem::size_of::<HMODULE>()).min(mod_handles.len());
    let mut out = Vec::with_capacity(count);
    let mut path_buf = [0u16; 512];

    for &hmod in &mod_handles[..count] {
        let mut info = MODULEINFO::default();
        if !K32GetModuleInformation(
            handle,
            hmod,
            &mut info,
            std::mem::size_of::<MODULEINFO>() as u32,
        )
        .as_bool()
        {
            continue;
        }
        let len = K32GetModuleFileNameExW(handle, hmod, &mut path_buf) as usize;
        let path = if len > 0 {
            utf16_z_to_string(&path_buf[..len.min(path_buf.len())])
        } else {
            String::new()
        };
        let name = path
            .rsplit(['\\', '/'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("(未知模块)")
            .to_string();

        out.push(ModuleMemInfo {
            name,
            path,
            base_addr: format!("0x{:016X}", info.lpBaseOfDll as usize),
            size: info.SizeOfImage as u64,
        });
    }
    out.sort_unstable_by(|a, b| b.size.cmp(&a.size));
    out
}

unsafe fn scan_virtual_regions(handle: HANDLE) -> (u64, u64, u64, u64, Vec<MemoryRegionInfo>) {
    let mut addr: usize = 0;
    let max_addr: usize = 0x7FFF_FFFF_FFFFusize;
    let mut private_commit = 0u64;
    let mut image_commit = 0u64;
    let mut mapped_commit = 0u64;
    let mut reserved_total = 0u64;
    let mut regions: Vec<MemoryRegionInfo> = Vec::with_capacity(256);
    let mut name_buf = [0u16; 512];

    while addr < max_addr {
        let mut mbi = MEMORY_BASIC_INFORMATION::default();
        let ret = VirtualQueryEx(
            handle,
            Some(addr as *const _),
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        );
        if ret == 0 || mbi.RegionSize == 0 {
            break;
        }
        let sz = mbi.RegionSize as u64;
        if mbi.State == MEM_COMMIT {
            let rtype = if mbi.Type == MEM_PRIVATE {
                private_commit = private_commit.saturating_add(sz);
                "Private"
            } else if mbi.Type == MEM_IMAGE {
                image_commit = image_commit.saturating_add(sz);
                "Image"
            } else if mbi.Type == MEM_MAPPED {
                mapped_commit = mapped_commit.saturating_add(sz);
                "Mapped"
            } else {
                "Other"
            };

            // Only resolve mapped file name for larger Image/Mapped regions to keep scan fast
            let mapped_file = if (mbi.Type == MEM_IMAGE || mbi.Type == MEM_MAPPED) && sz >= 64 * 1024
            {
                let len = K32GetMappedFileNameW(handle, mbi.BaseAddress, &mut name_buf) as usize;
                if len > 0 {
                    utf16_z_to_string(&name_buf[..len.min(name_buf.len())])
                } else {
                    String::new()
                }
            } else {
                String::new()
            };

            regions.push(MemoryRegionInfo {
                base_addr: format!("0x{:016X}", mbi.BaseAddress as usize),
                size: sz,
                region_type: rtype.to_string(),
                state: "Commit".to_string(),
                protect: format_protect(mbi.Protect.0),
                mapped_file,
            });
        } else if mbi.State == MEM_RESERVE {
            reserved_total = reserved_total.saturating_add(sz);
        }

        match addr.checked_add(mbi.RegionSize) {
            Some(next) if next > addr => addr = next,
            _ => break,
        }
    }

    regions.sort_unstable_by(|a, b| b.size.cmp(&a.size));
    regions.truncate(120);
    (
        private_commit,
        image_commit,
        mapped_commit,
        reserved_total,
        regions,
    )
}

fn format_protect(p: u32) -> String {
    let base = match p & 0xFF {
        x if x == PAGE_NOACCESS.0 => "NOACCESS",
        x if x == PAGE_READONLY.0 => "R",
        x if x == PAGE_READWRITE.0 => "RW",
        x if x == PAGE_WRITECOPY.0 => "WC",
        x if x == PAGE_EXECUTE.0 => "X",
        x if x == PAGE_EXECUTE_READ.0 => "RX",
        x if x == PAGE_EXECUTE_READWRITE.0 => "RWX",
        x if x == PAGE_EXECUTE_WRITECOPY.0 => "XWC",
        _ => "OTHER",
    };
    let mut s = base.to_string();
    if (p & PAGE_GUARD.0) != 0 {
        s.push_str("+G");
    }
    if (p & PAGE_NOCACHE.0) != 0 {
        s.push_str("+NC");
    }
    if (p & PAGE_WRITECOMBINE.0) != 0 {
        s.push_str("+WC");
    }
    s
}

pub fn classify_process(name: &str, exe_path: &str) -> (&'static str, &'static str) {
    let lower = name.to_ascii_lowercase();
    let path_lower = exe_path.to_ascii_lowercase();

    if matches!(
        lower.as_str(),
        "chrome.exe"
            | "msedge.exe"
            | "firefox.exe"
            | "brave.exe"
            | "opera.exe"
            | "arc.exe"
            | "vivaldi.exe"
            | "msedgewebview2.exe"
    ) {
        return ("浏览器", "#3b82f6");
    }

    if matches!(
        lower.as_str(),
        "code.exe"
            | "cursor.exe"
            | "devenv.exe"
            | "idea64.exe"
            | "clion64.exe"
            | "rustrover64.exe"
            | "node.exe"
            | "cargo.exe"
            | "rustc.exe"
            | "python.exe"
            | "pythonw.exe"
            | "java.exe"
            | "javaw.exe"
            | "docker.exe"
            | "com.docker.backend.exe"
            | "vmmem"
            | "vmmemwsl"
            | "windowsterminal.exe"
            | "pwsh.exe"
            | "powershell.exe"
            | "cmd.exe"
    ) {
        return ("开发工具", "#8b5cf6");
    }

    if matches!(
        lower.as_str(),
        "system"
            | "system idle process"
            | "svchost.exe"
            | "csrss.exe"
            | "lsass.exe"
            | "smss.exe"
            | "wininit.exe"
            | "winlogon.exe"
            | "services.exe"
            | "dwm.exe"
            | "explorer.exe"
            | "searchindexer.exe"
            | "msmpeng.exe"
            | "memory compression"
            | "registry"
            | "taskmgr.exe"
            | "audiodg.exe"
    ) || path_lower.starts_with("c:\\windows\\system32")
    {
        return ("系统核心", "#0ea5e9");
    }

    if matches!(
        lower.as_str(),
        "spotify.exe"
            | "vlc.exe"
            | "obs64.exe"
            | "steam.exe"
            | "steamwebhelper.exe"
            | "discord.exe"
            | "potplayermini64.exe"
            | "cloudmusic.exe"
            | "qqmusic.exe"
    ) {
        return ("媒体/游戏", "#ec4899");
    }

    ("应用进程", "#22c55e")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_live_ram_snapshot_and_self_inspect() {
        let snap = capture_ram_snapshot(None).expect("capture_ram_snapshot should succeed");
        assert!(snap.system.total_phys > 0);
        assert!(snap.system.process_count > 5);
        let pid = std::process::id();
        let self_proc = snap.processes.iter().find(|p| p.pid == pid);
        assert!(self_proc.is_some(), "should find current test process PID");

        let detail = inspect_process_memory(pid, self_proc);
        assert!(!detail.access_denied);
        assert!(!detail.modules.is_empty(), "should enumerate loaded DLL modules");
        assert!(detail.private_commit > 0 || detail.image_commit > 0);
    }
}
