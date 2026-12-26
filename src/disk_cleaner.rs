use rayon::prelude::*;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use windows_sys::Win32::UI::Shell::{
    SHEmptyRecycleBinW, SHQueryRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
    SHERB_NOSOUND, SHQUERYRBINFO,
};

/// Category for safe Windows cleanup targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanCategory {
    TempFiles,
    RecycleBin,
    WindowsUpdate,
    BrowserCache,
    ThumbCache,
}

/// A single scannable/cleanable disk target.
#[derive(Debug, Clone)]
pub struct CleanTarget {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: CleanCategory,
    pub path_display: String,
    pub paths: Vec<PathBuf>,
    pub selected: bool,
    pub read_only: bool,
    pub size_bytes: u64,
    pub file_count: usize,
    pub last_error: Option<String>,
}

/// Outcome of a dry-run or live cleanup pass.
#[derive(Debug, Clone, Default)]
pub struct CleanReport {
    pub bytes_freed: u64,
    pub files_deleted: usize,
    pub files_skipped: usize,
    pub errors: Vec<String>,
}

/// Item returned by the folder size analyzer.
#[derive(Debug, Clone)]
pub struct LargeItem {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: u64,
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).map(PathBuf::from)
}

fn collect_firefox_caches(local_app_data: &Path) -> Vec<PathBuf> {
    let profiles_dir = local_app_data.join("Mozilla").join("Firefox").join("Profiles");
    let Ok(rd) = fs::read_dir(profiles_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.filter_map(Result::ok) {
        let p = entry.path().join("cache2");
        if p.is_dir() {
            out.push(p);
        }
    }
    out
}

/// Builds the default list of safe Windows disk cleanup targets.
pub fn default_targets() -> Vec<CleanTarget> {
    let mut targets = Vec::new();

    // 1. User %TEMP%
    let user_temp = std::env::temp_dir();
    targets.push(CleanTarget {
        id: "user_temp".to_string(),
        name: "User Temp Files".to_string(),
        description: "Temporary files created by user applications (%TEMP%). Locked files are skipped.".to_string(),
        category: CleanCategory::TempFiles,
        path_display: user_temp.to_string_lossy().into_owned(),
        paths: vec![user_temp],
        selected: true,
        read_only: false,
        size_bytes: 0,
        file_count: 0,
        last_error: None,
    });

    // 2. Recycle Bin
    targets.push(CleanTarget {
        id: "recycle_bin".to_string(),
        name: "Recycle Bin".to_string(),
        description: "Deleted files waiting in the Windows Recycle Bin across drives.".to_string(),
        category: CleanCategory::RecycleBin,
        path_display: "Shell::RecycleBin".to_string(),
        paths: Vec::new(),
        selected: true,
        read_only: false,
        size_bytes: 0,
        file_count: 0,
        last_error: None,
    });

    // 3. Windows Temp
    let win_dir = env_path("WINDIR").unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let win_temp = win_dir.join("Temp");
    targets.push(CleanTarget {
        id: "windows_temp".to_string(),
        name: "Windows Temp".to_string(),
        description: "System-wide temporary directory (requires admin for most files; locked items skipped).".to_string(),
        category: CleanCategory::TempFiles,
        path_display: win_temp.to_string_lossy().into_owned(),
        paths: vec![win_temp],
        selected: false,
        read_only: false,
        size_bytes: 0,
        file_count: 0,
        last_error: None,
    });

    // 4. Windows Update Download Cache (read-only informational by default)
    let wu_cache = win_dir.join("SoftwareDistribution").join("Download");
    targets.push(CleanTarget {
        id: "windows_update".to_string(),
        name: "Windows Update Cache".to_string(),
        description: "Read-only size inspection of downloaded Windows Update packages (use Disk Cleanup for removal).".to_string(),
        category: CleanCategory::WindowsUpdate,
        path_display: wu_cache.to_string_lossy().into_owned(),
        paths: vec![wu_cache],
        selected: false,
        read_only: true,
        size_bytes: 0,
        file_count: 0,
        last_error: None,
    });

    if let Some(local) = env_path("LOCALAPPDATA") {
        // 5. Browser Caches
        let mut browser_paths = Vec::new();
        let candidates = [
            local.join(r"Microsoft\Edge\User Data\Default\Cache"),
            local.join(r"Microsoft\Edge\User Data\Default\Code Cache"),
            local.join(r"Google\Chrome\User Data\Default\Cache"),
            local.join(r"Google\Chrome\User Data\Default\Code Cache"),
            local.join(r"BraveSoftware\Brave-Browser\User Data\Default\Cache"),
            local.join(r"BraveSoftware\Brave-Browser\User Data\Default\Code Cache"),
        ];
        for c in candidates {
            if c.exists() {
                browser_paths.push(c);
            }
        }
        browser_paths.extend(collect_firefox_caches(&local));
        if !browser_paths.is_empty() {
            targets.push(CleanTarget {
                id: "browser_cache".to_string(),
                name: "Browser Caches".to_string(),
                description: "Web caches for Edge, Chrome, Brave, and Firefox (close browsers for best results).".to_string(),
                category: CleanCategory::BrowserCache,
                path_display: format!("{} cache folders", browser_paths.len()),
                paths: browser_paths,
                selected: false,
                read_only: false,
                size_bytes: 0,
                file_count: 0,
                last_error: None,
            });
        }

        // 6. Thumbnail cache
        let explorer_dir = local.join(r"Microsoft\Windows\Explorer");
        if explorer_dir.exists() {
            targets.push(CleanTarget {
                id: "thumb_cache".to_string(),
                name: "Thumbnail Cache".to_string(),
                description: "Explorer thumbnail databases (thumbcache_*.db). Safely rebuilt on demand.".to_string(),
                category: CleanCategory::ThumbCache,
                path_display: explorer_dir.to_string_lossy().into_owned(),
                paths: vec![explorer_dir],
                selected: false,
                read_only: false,
                size_bytes: 0,
                file_count: 0,
                last_error: None,
            });
        }
    }

    targets
}

/// Query total Recycle Bin size and item count across all drives.
pub fn query_recycle_bin() -> (u64, u64) {
    let mut info: SHQUERYRBINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHQUERYRBINFO>() as u32;
    // SAFETY: valid struct with cbSize set; null root queries all drives.
    let hr = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) };
    if hr == 0 {
        (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64)
    } else {
        (0, 0)
    }
}

/// Empty the Windows Recycle Bin.
/// When `confirm` is `false`, suppresses confirmation UI, progress UI, and sound.
pub fn empty_recycle_bin(confirm: bool) -> Result<(), String> {
    let flags = if confirm {
        0
    } else {
        SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND
    };
    // SAFETY: standard Win32 Shell call.
    let hr = unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), flags) };
    // S_OK (0) or E_UNEXPECTED (0x8000FFFF, commonly returned when already empty)
    if hr == 0 || hr as u32 == 0x8000_FFFF {
        Ok(())
    } else {
        Err(format!("SHEmptyRecycleBinW failed (HRESULT 0x{:08X})", hr as u32))
    }
}

fn is_thumbcache_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|s| {
            let lower = s.to_lowercase();
            lower.starts_with("thumbcache_") && lower.ends_with(".db")
        })
        .unwrap_or(false)
}

/// Recursively compute `(total_bytes, file_count)` in parallel using `rayon`.
pub fn dir_size_parallel(root: &Path) -> (u64, usize) {
    if !root.exists() {
        return (0, 0);
    }
    if root.is_file() {
        let sz = fs::symlink_metadata(root).map(|m| m.len()).unwrap_or(0);
        return (sz, 1);
    }
    let Ok(rd) = fs::read_dir(root) else {
        return (0, 0);
    };

    let entries: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
    entries
        .into_par_iter()
        .map(|p| {
            let Ok(meta) = fs::symlink_metadata(&p) else {
                return (0_u64, 0_usize);
            };
            let ft = meta.file_type();
            if ft.is_symlink() {
                (0, 0)
            } else if ft.is_dir() {
                dir_size_parallel(&p)
            } else if ft.is_file() {
                (meta.len(), 1)
            } else {
                (0, 0)
            }
        })
        .reduce(|| (0, 0), |a, b| (a.0.saturating_add(b.0), a.1.saturating_add(b.1)))
}

fn scan_thumbcache_dir(dir: &Path) -> (u64, usize) {
    let Ok(rd) = fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut bytes = 0_u64;
    let mut count = 0_usize;
    for entry in rd.filter_map(Result::ok) {
        let p = entry.path();
        if is_thumbcache_file(&p) {
            if let Ok(m) = fs::symlink_metadata(&p) {
                if m.is_file() {
                    bytes = bytes.saturating_add(m.len());
                    count = count.saturating_add(1);
                }
            }
        }
    }
    (bytes, count)
}

/// Scan all cleanup targets in parallel and populate `size_bytes`, `file_count`, and `last_error`.
pub fn scan_targets(targets: &mut [CleanTarget]) {
    targets.par_iter_mut().for_each(|target| {
        target.last_error = None;
        match target.category {
            CleanCategory::RecycleBin => {
                let (bytes, count) = query_recycle_bin();
                target.size_bytes = bytes;
                target.file_count = count as usize;
            }
            CleanCategory::ThumbCache => {
                let (mut total_b, mut total_c) = (0_u64, 0_usize);
                for p in &target.paths {
                    let (b, c) = scan_thumbcache_dir(p);
                    total_b = total_b.saturating_add(b);
                    total_c = total_c.saturating_add(c);
                }
                target.size_bytes = total_b;
                target.file_count = total_c;
            }
            _ => {
                let (b, c) = target
                    .paths
                    .par_iter()
                    .map(|p| dir_size_parallel(p))
                    .reduce(|| (0, 0), |a, b| (a.0.saturating_add(b.0), a.1.saturating_add(b.1)));
                target.size_bytes = b;
                target.file_count = c;
            }
        }
    });
}

fn clean_dir_contents(root: &Path, dry_run: bool, only_thumbcache: bool, report: &mut CleanReport) {
    let Ok(rd) = fs::read_dir(root) else {
        return;
    };
    for entry in rd.filter_map(Result::ok) {
        let p = entry.path();
        if only_thumbcache && !is_thumbcache_file(&p) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&p) else {
            report.files_skipped += 1;
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            clean_dir_contents(&p, dry_run, false, report);
            if !dry_run {
                // Remove empty subdirectory if nothing remained locked inside.
                let _ = fs::remove_dir(&p);
            }
        } else if ft.is_file() {
            let sz = meta.len();
            if dry_run {
                report.bytes_freed = report.bytes_freed.saturating_add(sz);
                report.files_deleted += 1;
            } else {
                match fs::remove_file(&p) {
                    Ok(()) => {
                        report.bytes_freed = report.bytes_freed.saturating_add(sz);
                        report.files_deleted += 1;
                    }
                    Err(_) => {
                        report.files_skipped += 1;
                    }
                }
            }
        }
    }
}

/// Clean all selected, non-read-only targets.
/// When `dry_run` is `true`, computes exact reclaimable bytes/count without deleting anything.
pub fn clean_targets(targets: &[CleanTarget], dry_run: bool) -> CleanReport {
    let mut report = CleanReport::default();
    for target in targets {
        if !target.selected || target.read_only {
            continue;
        }
        match target.category {
            CleanCategory::RecycleBin => {
                let (bytes, count) = query_recycle_bin();
                if dry_run {
                    report.bytes_freed = report.bytes_freed.saturating_add(bytes);
                    report.files_deleted += count as usize;
                } else {
                    match empty_recycle_bin(false) {
                        Ok(()) => {
                            report.bytes_freed = report.bytes_freed.saturating_add(bytes);
                            report.files_deleted += count as usize;
                        }
                        Err(e) => report.errors.push(format!("{}: {e}", target.name)),
                    }
                }
            }
            CleanCategory::ThumbCache => {
                for p in &target.paths {
                    clean_dir_contents(p, dry_run, true, &mut report);
                }
            }
            _ => {
                for p in &target.paths {
                    clean_dir_contents(p, dry_run, false, &mut report);
                }
            }
        }
    }
    report
}

fn collect_large_files(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<LargeItem>) {
    if depth > max_depth {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.filter_map(Result::ok) {
        let p = entry.path();
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            if depth < max_depth {
                collect_large_files(&p, depth + 1, max_depth, out);
            }
        } else if ft.is_file() {
            let sz = meta.len();
            if sz > 0 {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                out.push(LargeItem {
                    path: p,
                    name,
                    is_dir: false,
                    size_bytes: sz,
                });
            }
        }
    }
}

/// Parallel folder size analyzer returning the top-N largest immediate entries
/// (folders sized recursively) plus largest nested files up to `max_depth`.
pub fn find_largest_items(root: &Path, top_n: usize, max_depth: usize) -> Vec<LargeItem> {
    if top_n == 0 || !root.is_dir() {
        return Vec::new();
    }
    let Ok(rd) = fs::read_dir(root) else {
        return Vec::new();
    };
    let children: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();

    let mut items: Vec<LargeItem> = children
        .into_par_iter()
        .filter_map(|p| {
            let meta = fs::symlink_metadata(&p).ok()?;
            let ft = meta.file_type();
            if ft.is_symlink() {
                return None;
            }
            let is_dir = ft.is_dir();
            let size_bytes = if is_dir {
                dir_size_parallel(&p).0
            } else {
                meta.len()
            };
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.to_string_lossy().into_owned());
            Some(LargeItem {
                path: p,
                name,
                is_dir,
                size_bytes,
            })
        })
        .collect();

    if max_depth > 1 {
        let mut seen: HashSet<PathBuf> = items.iter().map(|i| i.path.clone()).collect();
        let mut nested_files = Vec::new();
        for item in &items {
            if item.is_dir {
                collect_large_files(&item.path, 2, max_depth, &mut nested_files);
            }
        }
        nested_files.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        nested_files.truncate(top_n);
        for nf in nested_files {
            if seen.insert(nf.path.clone()) {
                items.push(nf);
            }
        }
    }

    items.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then_with(|| a.name.cmp(&b.name)));
    items.truncate(top_n);
    items
}

/// Non-blocking wrapper around disk scanning, cleaning, and folder analysis.
pub struct DiskCleanerEngine {
    busy: Arc<AtomicBool>,
    scan_tx: mpsc::Sender<Vec<CleanTarget>>,
    scan_rx: mpsc::Receiver<Vec<CleanTarget>>,
    clean_tx: mpsc::Sender<CleanReport>,
    clean_rx: mpsc::Receiver<CleanReport>,
    analyze_tx: mpsc::Sender<(PathBuf, Vec<LargeItem>)>,
    analyze_rx: mpsc::Receiver<(PathBuf, Vec<LargeItem>)>,
}

impl Default for DiskCleanerEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DiskCleanerEngine {
    pub fn new() -> Self {
        let (scan_tx, scan_rx) = mpsc::channel();
        let (clean_tx, clean_rx) = mpsc::channel();
        let (analyze_tx, analyze_rx) = mpsc::channel();
        Self {
            busy: Arc::new(AtomicBool::new(false)),
            scan_tx,
            scan_rx,
            clean_tx,
            clean_rx,
            analyze_tx,
            analyze_rx,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    pub fn start_scan(&self, mut targets: Vec<CleanTarget>) {
        let busy = Arc::clone(&self.busy);
        let tx = self.scan_tx.clone();
        busy.store(true, Ordering::SeqCst);
        std::thread::spawn(move || {
            scan_targets(&mut targets);
            busy.store(false, Ordering::SeqCst);
            let _ = tx.send(targets);
        });
    }

    pub fn poll_scan(&self) -> Option<Vec<CleanTarget>> {
        let mut latest = None;
        while let Ok(v) = self.scan_rx.try_recv() {
            latest = Some(v);
        }
        latest
    }

    pub fn start_clean(&self, targets: Vec<CleanTarget>, dry_run: bool) {
        let busy = Arc::clone(&self.busy);
        let tx = self.clean_tx.clone();
        busy.store(true, Ordering::SeqCst);
        std::thread::spawn(move || {
            let report = clean_targets(&targets, dry_run);
            busy.store(false, Ordering::SeqCst);
            let _ = tx.send(report);
        });
    }

    pub fn poll_clean(&self) -> Option<CleanReport> {
        let mut latest = None;
        while let Ok(v) = self.clean_rx.try_recv() {
            latest = Some(v);
        }
        latest
    }

    pub fn start_analyze(&self, root: PathBuf, top_n: usize, max_depth: usize) {
        let busy = Arc::clone(&self.busy);
        let tx = self.analyze_tx.clone();
        busy.store(true, Ordering::SeqCst);
        std::thread::spawn(move || {
            let items = find_largest_items(&root, top_n, max_depth);
            busy.store(false, Ordering::SeqCst);
            let _ = tx.send((root, items));
        });
    }

    pub fn poll_analyze(&self) -> Option<(PathBuf, Vec<LargeItem>)> {
        let mut latest = None;
        while let Ok(v) = self.analyze_rx.try_recv() {
            latest = Some(v);
        }
        latest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("rg_cleaner_test_{label}_{nanos}"));
        fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn dir_size_and_dry_run_clean() {
        let dir = make_temp_dir("dryrun");
        let sub = dir.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let f1 = dir.join("a.bin");
        let f2 = sub.join("b.bin");
        fs::write(&f1, vec![1_u8; 1024]).unwrap();
        fs::write(&f2, vec![2_u8; 2048]).unwrap();

        let (sz, count) = dir_size_parallel(&dir);
        assert_eq!(sz, 3072);
        assert_eq!(count, 2);

        let mut targets = vec![CleanTarget {
            id: "test".to_string(),
            name: "Test".to_string(),
            description: String::new(),
            category: CleanCategory::TempFiles,
            path_display: dir.to_string_lossy().into_owned(),
            paths: vec![dir.clone()],
            selected: true,
            read_only: false,
            size_bytes: 0,
            file_count: 0,
            last_error: None,
        }];
        scan_targets(&mut targets);
        assert_eq!(targets[0].size_bytes, 3072);
        assert_eq!(targets[0].file_count, 2);

        let dry = clean_targets(&targets, true);
        assert_eq!(dry.bytes_freed, 3072);
        assert_eq!(dry.files_deleted, 2);
        assert!(f1.exists() && f2.exists());

        let live = clean_targets(&targets, false);
        assert_eq!(live.bytes_freed, 3072);
        assert_eq!(live.files_deleted, 2);
        assert!(!f1.exists() && !f2.exists());
        assert!(dir.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_only_target_is_never_deleted() {
        let dir = make_temp_dir("readonly");
        let f = dir.join("keep.txt");
        fs::write(&f, b"important").unwrap();

        let targets = vec![CleanTarget {
            id: "ro".to_string(),
            name: "RO".to_string(),
            description: String::new(),
            category: CleanCategory::WindowsUpdate,
            path_display: dir.to_string_lossy().into_owned(),
            paths: vec![dir.clone()],
            selected: true,
            read_only: true,
            size_bytes: 9,
            file_count: 1,
            last_error: None,
        }];
        let report = clean_targets(&targets, false);
        assert_eq!(report.files_deleted, 0);
        assert!(f.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_largest_items_sorts_descending() {
        let dir = make_temp_dir("largest");
        fs::create_dir_all(dir.join("big_dir")).unwrap();
        fs::write(dir.join("small.txt"), vec![0_u8; 100]).unwrap();
        fs::write(dir.join("medium.txt"), vec![0_u8; 500]).unwrap();
        fs::write(dir.join("big_dir").join("huge.bin"), vec![0_u8; 4096]).unwrap();

        let top = find_largest_items(&dir, 3, 2);
        assert!(!top.is_empty());
        assert_eq!(top[0].size_bytes, 4096);
        assert!(top[0].is_dir);
        assert!(top.iter().any(|i| i.name == "huge.bin" && !i.is_dir));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_targets_include_temp_and_recycle() {
        let targets = default_targets();
        assert!(targets.iter().any(|t| t.category == CleanCategory::TempFiles));
        assert!(targets.iter().any(|t| t.category == CleanCategory::RecycleBin));
    }
}
