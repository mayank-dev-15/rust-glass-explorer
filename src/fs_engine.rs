use crate::config::{SortBy, SortOrder};
use chrono::{DateTime, Local};
use rayon::prelude::*;
use std::cmp::Ordering;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{mpsc, Arc};
use std::time::{Instant, SystemTime};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};

const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;

/// Windows logical drive classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveType {
    Fixed,
    Removable,
    Network,
    CdRom,
    RamDisk,
    Unknown,
}

impl DriveType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fixed => "Local Disk",
            Self::Removable => "Removable",
            Self::Network => "Network Drive",
            Self::CdRom => "CD/DVD",
            Self::RamDisk => "RAM Disk",
            Self::Unknown => "Drive",
        }
    }
}

/// Metadata and capacity for a Windows drive (`C:\`, `D:\`, etc.).
#[derive(Debug, Clone)]
pub struct DriveInfo {
    pub letter: char,
    pub root: PathBuf,
    pub label: String,
    pub drive_type: DriveType,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

impl DriveInfo {
    pub fn used_bytes(&self) -> u64 {
        self.total_bytes.saturating_sub(self.free_bytes)
    }

    pub fn used_fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.used_bytes() as f64 / self.total_bytes as f64) as f32
        }
    }

    pub fn display_name(&self) -> String {
        if self.label.is_empty() {
            format!("{} ({}:)", self.drive_type.label(), self.letter)
        } else {
            format!("{} ({}:)", self.label, self.letter)
        }
    }
}

/// Kind of filesystem entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Directory,
    File,
    Symlink,
}

/// A single file or directory entry with precomputed UI-friendly fields.
#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub name_lower: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub modified_str: String,
    pub extension: String,
    pub is_hidden: bool,
    pub is_readonly: bool,
    pub is_system: bool,
}

impl FileEntry {
    pub fn is_dir(&self) -> bool {
        self.kind == EntryKind::Directory
    }

    pub fn format_size(&self) -> String {
        if self.is_dir() {
            "<DIR>".to_string()
        } else {
            format_bytes(self.size)
        }
    }
}

/// Result of reading a directory.
#[derive(Debug, Clone)]
pub struct DirSnapshot {
    pub path: PathBuf,
    pub entries: Vec<FileEntry>,
    pub total_files: usize,
    pub total_dirs: usize,
    pub total_size: u64,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

/// Enumerates all mounted Windows logical drives with volume labels and free/total space.
pub fn enumerate_drives() -> Vec<DriveInfo> {
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();

    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root_str = format!("{letter}:\\");
        let root = PathBuf::from(&root_str);
        let wide_root: Vec<u16> = root_str.encode_utf16().chain(std::iter::once(0)).collect();

        let drive_type = match unsafe { GetDriveTypeW(wide_root.as_ptr()) } {
            2 => DriveType::Removable,
            3 => DriveType::Fixed,
            4 => DriveType::Network,
            5 => DriveType::CdRom,
            6 => DriveType::RamDisk,
            _ => DriveType::Unknown,
        };

        let mut free_avail: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free: u64 = 0;
        let space_ok = unsafe {
            GetDiskFreeSpaceExW(
                wide_root.as_ptr(),
                &mut free_avail,
                &mut total_bytes,
                &mut total_free,
            ) != 0
        };

        let mut vol_buf = [0u16; 261];
        let vol_ok = unsafe {
            GetVolumeInformationW(
                wide_root.as_ptr(),
                vol_buf.as_mut_ptr(),
                vol_buf.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            ) != 0
        };

        let label = if vol_ok {
            let len = vol_buf.iter().position(|&c| c == 0).unwrap_or(0);
            String::from_utf16_lossy(&vol_buf[..len]).trim().to_string()
        } else {
            String::new()
        };

        drives.push(DriveInfo {
            letter,
            root,
            label,
            drive_type,
            total_bytes: if space_ok { total_bytes } else { 0 },
            free_bytes: if space_ok { free_avail } else { 0 },
        });
    }

    drives
}

/// Reads a directory using parallel metadata extraction via Rayon.
pub fn read_dir_fast(path: &Path, show_hidden: bool) -> DirSnapshot {
    let start = Instant::now();
    let rd = match std::fs::read_dir(path) {
        Ok(rd) => rd,
        Err(e) => {
            return DirSnapshot {
                path: path.to_path_buf(),
                entries: Vec::new(),
                total_files: 0,
                total_dirs: 0,
                total_size: 0,
                elapsed_ms: start.elapsed().as_millis() as u64,
                error: Some(e.to_string()),
            };
        }
    };

    let raw_entries: Vec<std::fs::DirEntry> = rd.filter_map(Result::ok).collect();

    let entries: Vec<FileEntry> = raw_entries
        .into_par_iter()
        .filter_map(|de| {
            let name = de.file_name().to_string_lossy().into_owned();
            let entry_path = de.path();
            let meta = de.metadata().ok();

            let (kind, size, modified, attrs) = if let Some(ref m) = meta {
                let ft = m.file_type();
                let kind = if ft.is_dir() {
                    EntryKind::Directory
                } else if ft.is_symlink() {
                    EntryKind::Symlink
                } else {
                    EntryKind::File
                };
                let size = if kind == EntryKind::Directory { 0 } else { m.len() };
                (kind, size, m.modified().ok(), m.file_attributes())
            } else {
                let ft = de.file_type().ok()?;
                let kind = if ft.is_dir() {
                    EntryKind::Directory
                } else if ft.is_symlink() {
                    EntryKind::Symlink
                } else {
                    EntryKind::File
                };
                (kind, 0, None, 0)
            };

            let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN) != 0 || name.starts_with('.');
            let is_system = (attrs & FILE_ATTRIBUTE_SYSTEM) != 0;
            let is_readonly = (attrs & FILE_ATTRIBUTE_READONLY) != 0;

            if !show_hidden && (is_hidden || is_system) {
                return None;
            }

            let extension = if kind == EntryKind::Directory {
                String::new()
            } else {
                entry_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .unwrap_or_default()
            };

            let modified_str = modified
                .map(|t| {
                    let dt: DateTime<Local> = t.into();
                    dt.format("%Y-%m-%d %H:%M").to_string()
                })
                .unwrap_or_default();

            let name_lower = name.to_ascii_lowercase();

            Some(FileEntry {
                name,
                name_lower,
                path: entry_path,
                kind,
                size,
                modified,
                modified_str,
                extension,
                is_hidden,
                is_readonly,
                is_system,
            })
        })
        .collect();

    let mut total_files = 0usize;
    let mut total_dirs = 0usize;
    let mut total_size = 0u64;
    for e in &entries {
        if e.is_dir() {
            total_dirs += 1;
        } else {
            total_files += 1;
            total_size = total_size.saturating_add(e.size);
        }
    }

    DirSnapshot {
        path: path.to_path_buf(),
        entries,
        total_files,
        total_dirs,
        total_size,
        elapsed_ms: start.elapsed().as_millis() as u64,
        error: None,
    }
}

/// Sorts directory entries in-place, always keeping directories grouped before files.
pub fn sort_entries(entries: &mut [FileEntry], sort_by: SortBy, order: SortOrder) {
    entries.par_sort_unstable_by(|a, b| {
        let dir_cmp = b.is_dir().cmp(&a.is_dir());
        if dir_cmp != Ordering::Equal {
            return dir_cmp;
        }
        let primary = match sort_by {
            SortBy::Name => a.name_lower.cmp(&b.name_lower),
            SortBy::Size => a.size.cmp(&b.size).then_with(|| a.name_lower.cmp(&b.name_lower)),
            SortBy::Modified => a
                .modified
                .cmp(&b.modified)
                .then_with(|| a.name_lower.cmp(&b.name_lower)),
            SortBy::Extension => a
                .extension
                .cmp(&b.extension)
                .then_with(|| a.name_lower.cmp(&b.name_lower)),
        };
        match order {
            SortOrder::Ascending => primary,
            SortOrder::Descending => primary.reverse(),
        }
    });
}

/// Formats a byte count into a human-readable string (`B`, `KB`, `MB`, `GB`, `TB`).
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx + 1 < UNITS.len() {
        val /= 1024.0;
        idx += 1;
    }
    if val >= 100.0 {
        format!("{val:.0} {}", UNITS[idx])
    } else if val >= 10.0 {
        format!("{val:.1} {}", UNITS[idx])
    } else {
        format!("{val:.2} {}", UNITS[idx])
    }
}

/// Non-blocking background directory loader that supersedes stale requests.
pub struct DirLoader {
    latest_id: Arc<AtomicU64>,
    tx: mpsc::Sender<(u64, DirSnapshot)>,
    rx: mpsc::Receiver<(u64, DirSnapshot)>,
}

impl Default for DirLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl DirLoader {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            latest_id: Arc::new(AtomicU64::new(0)),
            tx,
            rx,
        }
    }

    /// Schedules a directory read on Rayon and returns its `request_id`.
    pub fn request_load(
        &self,
        path: PathBuf,
        show_hidden: bool,
        sort_by: SortBy,
        sort_order: SortOrder,
    ) -> u64 {
        let id = self.latest_id.fetch_add(1, AtomicOrdering::SeqCst) + 1;
        let latest = Arc::clone(&self.latest_id);
        let tx = self.tx.clone();

        rayon::spawn(move || {
            if latest.load(AtomicOrdering::SeqCst) != id {
                return;
            }
            let mut snap = read_dir_fast(&path, show_hidden);
            if latest.load(AtomicOrdering::SeqCst) != id {
                return;
            }
            sort_entries(&mut snap.entries, sort_by, sort_order);
            let _ = tx.send((id, snap));
        });

        id
    }

    /// Polls for the newest completed directory snapshot without blocking.
    pub fn poll(&self) -> Option<(u64, DirSnapshot)> {
        let mut newest = None;
        while let Ok(item) = self.rx.try_recv() {
            newest = Some(item);
        }
        newest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drives_enumerate_non_empty() {
        let drives = enumerate_drives();
        assert!(!drives.is_empty(), "expected at least one logical drive");
        assert!(drives.iter().any(|d| d.root.exists()));
    }

    #[test]
    fn read_and_sort_temp_dir() {
        let tmp = std::env::temp_dir();
        let mut snap = read_dir_fast(&tmp, false);
        assert!(snap.error.is_none());
        sort_entries(&mut snap.entries, SortBy::Name, SortOrder::Ascending);
        // Verify directories precede files
        let first_file = snap.entries.iter().position(|e| !e.is_dir());
        if let Some(ff) = first_file {
            assert!(snap.entries[ff..].iter().all(|e| !e.is_dir()));
        }
    }

    #[test]
    fn format_bytes_units() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.50 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.00 MB");
    }
}
