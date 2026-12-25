use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Video,
    Photo,
    Audio,
    Document,
    Archive,
    Installer,
    Other,
}

impl Kind {
    pub fn of(path: &Path) -> Kind {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match ext.as_str() {
            "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "3gp" | "ts" | "wmv" | "flv" => {
                Kind::Video
            }
            "jpg" | "jpeg" | "png" | "webp" | "gif" | "heic" | "heif" | "avif" | "bmp" | "dng"
            | "raw" => Kind::Photo,
            "mp3" | "m4a" | "flac" | "wav" | "ogg" | "opus" | "aac" => Kind::Audio,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "txt"
            | "md" | "epub" => Kind::Document,
            "zip" | "tar" | "gz" | "xz" | "zst" | "bz2" | "7z" | "rar" => Kind::Archive,
            "apk" | "apks" | "xapk" | "deb" | "rpm" | "appimage" | "exe" | "msi" | "iso"
            | "img" => Kind::Installer,
            _ => Kind::Other,
        }
    }
}

/// A file as the last scan saw it. `size` and `modified` are sent back when
/// asking to clean it, so a file that changed in between is left alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: PathBuf,
    /// Length in bytes.
    pub size: u64,
    /// Seconds since 1970.
    pub modified: i64,
    pub kind: Kind,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("This file is gone.")]
    Gone,
    #[error("This file changed since the last scan, so it was left alone.")]
    Changed,
    #[error("This folder is protected.")]
    Protected,
    #[error("The copy to keep is missing or different, so nothing was removed.")]
    NoKeeper,
    #[error("This file is on another drive.")]
    OtherDrive,
    #[error("Stopped.")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, Error>;
