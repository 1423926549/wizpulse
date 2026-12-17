use crate::models::DriveInfo;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

pub fn list_drives() -> Vec<DriveInfo> {
    let mut buf = vec![0u16; 512];
    let len = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    if len == 0 {
        return Vec::new();
    }
    let slice = &buf[..len.min(buf.len())];
    let mut drives = Vec::new();
    for part in slice.split(|&c| c == 0) {
        if part.is_empty() {
            continue;
        }
        let mut wpath: Vec<u16> = part.to_vec();
        wpath.push(0);
        let letter = OsString::from_wide(part).to_string_lossy().to_string();

        let dtype = unsafe { GetDriveTypeW(PCWSTR(wpath.as_ptr())) };
        let drive_type = match dtype {
            3 => "本地磁盘",
            2 => "可移动磁盘",
            4 => "网络驱动器",
            5 => "光驱",
            6 => "RAM 磁盘",
            _ => "其他设备",
        }
        .to_string();

        let mut vol_name = [0u16; 260];
        let mut fs_name = [0u16; 64];
        let vol_ok = unsafe {
            GetVolumeInformationW(
                PCWSTR(wpath.as_ptr()),
                Some(&mut vol_name),
                None,
                None,
                None,
                Some(&mut fs_name),
            )
            .is_ok()
        };

        let label = if vol_ok {
            utf16_z_to_string(&vol_name)
        } else {
            String::new()
        };
        let fs_type = if vol_ok {
            utf16_z_to_string(&fs_name)
        } else {
            String::new()
        };

        let mut avail = 0u64;
        let mut total = 0u64;
        let mut free = 0u64;
        let space_ok = unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(wpath.as_ptr()),
                Some(&mut avail),
                Some(&mut total),
                Some(&mut free),
            )
            .is_ok()
        };
        if !space_ok {
            total = 0;
            free = 0;
        }

        let is_ntfs = fs_type.eq_ignore_ascii_case("NTFS");
        drives.push(DriveInfo {
            letter,
            label,
            fs_type,
            drive_type,
            total_bytes: total,
            free_bytes: free,
            used_bytes: total.saturating_sub(free),
            is_ntfs,
        });
    }
    drives
}

pub fn get_volume_cluster_size(path: &str) -> u64 {
    let root = extract_drive_root(path);
    let Some(root_str) = root else {
        return 4096;
    };
    let mut w: Vec<u16> = root_str.encode_utf16().collect();
    w.push(0);
    let mut spc = 0u32;
    let mut bps = 0u32;
    let mut free_clusters = 0u32;
    let mut total_clusters = 0u32;
    let ok = unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceW(
            PCWSTR(w.as_ptr()),
            Some(&mut spc),
            Some(&mut bps),
            Some(&mut free_clusters),
            Some(&mut total_clusters),
        )
        .is_ok()
    };
    if ok && spc > 0 && bps > 0 {
        (spc as u64) * (bps as u64)
    } else {
        4096
    }
}

pub fn extract_drive_root(path: &str) -> Option<String> {
    let trimmed = path.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_uppercase();
        return Some(format!("{}:\\", drive));
    }
    None
}

pub fn is_volume_root(path: &str) -> Option<char> {
    let trimmed = path.trim().trim_end_matches(['\\', '/']);
    let bytes = trimmed.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some((bytes[0] as char).to_ascii_uppercase())
    } else {
        None
    }
}

pub fn utf16_z_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end])
        .to_string_lossy()
        .to_string()
}
