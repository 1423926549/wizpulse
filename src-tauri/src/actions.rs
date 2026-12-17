use std::path::Path;
use std::process::Command;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub fn open_in_explorer(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    if !p.exists() {
        return Err(format!("路径不存在: {}", path));
    }
    if p.is_dir() {
        Command::new("explorer.exe")
            .arg(path)
            .spawn()
            .map_err(|e| format!("打开资源管理器失败: {}", e))?;
    } else {
        Command::new("explorer.exe")
            .arg(format!("/select,{}", path))
            .spawn()
            .map_err(|e| format!("打开资源管理器失败: {}", e))?;
    }
    Ok(())
}

pub fn move_to_recycle_bin(path: &str) -> Result<(), String> {
    if !Path::new(path).exists() {
        return Err(format!("目标不存在: {}", path));
    }
    trash::delete(path).map_err(|e| format!("移入回收站失败: {}", e))
}

pub fn terminate_process(pid: u32) -> Result<(), String> {
    if pid <= 4 {
        return Err("禁止结束系统关键内核进程".into());
    }
    if pid == std::process::id() {
        return Err("禁止结束扫描器自身进程".into());
    }
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, false, pid)
            .map_err(|e| format!("无法获取结束进程权限（可能需要管理员权限）: {}", e))?;
        let res = TerminateProcess(handle, 1);
        let _ = CloseHandle(handle);
        res.map_err(|e| format!("结束进程失败: {}", e))
    }
}

pub fn relaunch_as_admin() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("获取程序路径失败: {}", e))?;
    let exe_str = exe.to_string_lossy().to_string();
    let mut wide: Vec<u16> = exe_str.encode_utf16().collect();
    wide.push(0);

    let res = unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("runas"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };

    if (res.0 as isize) <= 32 {
        return Err("用户取消了管理员权限提升或启动失败".into());
    }
    std::process::exit(0);
}

pub fn save_csv_to_downloads(filename: &str, content: &str) -> Result<String, String> {
    let base = std::env::var("USERPROFILE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    let downloads = base.join("Downloads");
    let target_dir = if downloads.exists() { downloads } else { base };
    let safe_name: String = filename
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    let out_path = target_dir.join(safe_name);
    // Write UTF-8 with BOM so Excel opens Chinese CSV cleanly without garbled text
    let mut data = Vec::with_capacity(3 + content.len());
    data.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    data.extend_from_slice(content.as_bytes());
    std::fs::write(&out_path, data).map_err(|e| format!("写入 CSV 文件失败: {}", e))?;
    Ok(out_path.to_string_lossy().to_string())
}
