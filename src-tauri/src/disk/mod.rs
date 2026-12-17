pub mod drives;
pub mod mft;
pub mod walker;

use crate::disk::drives::{is_volume_root, list_drives};
use crate::disk::mft::{scan_ntfs_mft, MftError};
use crate::disk::walker::scan_directory_parallel;
use crate::models::{DiskScanIndex, DiskScanProgress};
use std::sync::atomic::AtomicBool;

pub fn scan_disk<F>(
    target_path: &str,
    prefer_mft: bool,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<DiskScanIndex, String>
where
    F: FnMut(DiskScanProgress) + Send,
{
    let mut fallback_reason = None;

    if prefer_mft {
        if let Some(drive_letter) = is_volume_root(target_path) {
            let drives = list_drives();
            let root_upper = format!("{}:\\", drive_letter);
            let is_ntfs = drives
                .iter()
                .find(|d| d.letter.eq_ignore_ascii_case(&root_upper))
                .map(|d| d.is_ntfs)
                .unwrap_or(false);

            if is_ntfs {
                match scan_ntfs_mft(drive_letter, cancel, &mut on_progress) {
                    Ok(index) => return Ok(index),
                    Err(MftError::Cancelled) => return Err("扫描已取消".into()),
                    Err(MftError::AccessDenied) => {
                        fallback_reason = Some(
                            "读取 NTFS MFT 需要管理员权限，已自动切换为多线程目录扫描".into(),
                        );
                    }
                    Err(MftError::Unsupported(msg)) | Err(MftError::Io(msg)) => {
                        fallback_reason =
                            Some(format!("MFT 直读不可用（{}），已切换为多线程目录扫描", msg));
                    }
                }
            }
        }
    }

    scan_directory_parallel(target_path, fallback_reason, cancel, on_progress)
}

pub fn classify_extension(ext: &str) -> (u8, &'static str, &'static str) {
    match ext {
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "m2ts" => {
            (1, "视频媒体", "#e11d48")
        }
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "psd" | "raw" | "heic"
        | "ico" | "tiff" => (2, "图像文件", "#0ea5e9"),
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" => {
            (3, "音频文件", "#14b8a6")
        }
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" | "cab" => {
            (4, "压缩归档", "#f59e0b")
        }
        "exe" | "dll" | "sys" | "msi" | "so" | "dylib" | "pdb" | "lib" | "obj" | "rlib" => {
            (5, "程序与库", "#8b5cf6")
        }
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "c" | "cpp" | "h" | "hpp" | "cs" | "go"
        | "java" | "json" | "toml" | "yaml" | "yml" | "html" | "css" | "xml" | "md" => {
            (6, "源码与配置", "#22c55e")
        }
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "csv" | "epub" => {
            (7, "文档表格", "#3b82f6")
        }
        "iso" | "img" | "vhd" | "vhdx" | "vmdk" | "vdi" | "ova" | "wim" | "esd" => {
            (8, "磁盘镜像", "#ec4899")
        }
        "db" | "sqlite" | "sqlite3" | "mdb" | "ldf" | "mdf" | "log" | "dmp" | "bak" => {
            (9, "数据与日志", "#f97316")
        }
        _ => (0, "其他文件", "#64748b"),
    }
}
