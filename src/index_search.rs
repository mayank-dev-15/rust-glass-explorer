use crate::search::fuzzy_score;
use rayon::prelude::*;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Instant, UNIX_EPOCH};

const CACHE_MAGIC: &[u8; 8] = b"RGIDX01\0";

/// Compact indexed filesystem entry held in RAM.
#[derive(Debug, Clone)]
pub struct IndexedEntry {
    pub path: PathBuf,
    pub name: String,
    pub name_lower: String,
    pub ext_lower: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_unix: u64,
}

/// Result returned by [`query_entries`] / [`FileIndex::query`].
#[derive(Debug, Clone)]
pub struct IndexQueryResult {
    pub path: PathBuf,
    pub name: String,
    pub parent_display: String,
    pub ext: String,
    pub is_dir: bool,
    pub size: u64,
    pub score: i64,
    pub matched_indices: Vec<usize>,
}

/// Snapshot of indexer status for UI badges and settings panels.
#[derive(Debug, Clone)]
pub struct IndexStats {
    pub total_entries: usize,
    pub indexing: bool,
    pub roots: Vec<PathBuf>,
    pub last_build_ms: u64,
    pub cache_path: PathBuf,
}

/// Default Windows user directories to index.
pub fn default_index_roots() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) else {
        return Vec::new();
    };
    ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"]
        .iter()
        .map(|sub| home.join(sub))
        .filter(|p| p.is_dir())
        .collect()
}

/// Default disk cache location (`%APPDATA%\rust-glass-explorer\file_index.bin`).
pub fn default_cache_path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("rust-glass-explorer")
        .join("file_index.bin")
}

fn make_entry(path: PathBuf, is_dir: bool, size: u64, modified_unix: u64) -> IndexedEntry {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let name_lower = name.to_lowercase();
    let ext_lower = if is_dir {
        String::new()
    } else {
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default()
    };
    IndexedEntry {
        path,
        name,
        name_lower,
        ext_lower,
        is_dir,
        size,
        modified_unix,
    }
}

fn should_skip_dir(name: &str) -> bool {
    matches!(
        name,
        ".git" | "node_modules" | "target" | "$Recycle.Bin" | "System Volume Information" | "WinSxS"
    )
}

#[derive(Default)]
struct ParsedQuery {
    ext_filter: Option<String>,
    only_dirs: bool,
    only_files: bool,
    text_terms: Vec<String>,
}

fn parse_query(raw: &str) -> ParsedQuery {
    let mut pq = ParsedQuery::default();
    for tok in raw.split_whitespace() {
        let lower = tok.to_ascii_lowercase();
        if let Some(ext) = lower.strip_prefix("ext:") {
            let clean = ext.trim_start_matches('.').to_string();
            if !clean.is_empty() {
                pq.ext_filter = Some(clean);
            }
        } else if let Some(ext) = lower.strip_prefix("*.") {
            if !ext.is_empty() {
                pq.ext_filter = Some(ext.to_string());
            }
        } else if lower == "type:dir" || lower == "dir:" || lower == "is:dir" {
            pq.only_dirs = true;
            pq.only_files = false;
        } else if lower == "type:file" || lower == "file:" || lower == "is:file" {
            pq.only_files = true;
            pq.only_dirs = false;
        } else {
            pq.text_terms.push(tok.to_string());
        }
    }
    pq
}

/// Instant fuzzy / prefix / extension query over an in-memory slice of [`IndexedEntry`].
///
/// Supported syntax:
/// - `ext:rs` or `*.rs` to filter by file extension
/// - `type:dir` / `dir:` or `type:file` / `file:`
/// - Free text terms matched with exact, prefix, and fuzzy subsequence scoring
pub fn query_entries(
    entries: &[IndexedEntry],
    query: &str,
    max_results: usize,
) -> Vec<IndexQueryResult> {
    if max_results == 0 || query.trim().is_empty() {
        return Vec::new();
    }
    let pq = parse_query(query);
    let combined = pq.text_terms.join(" ");
    let combined_lower = combined.to_lowercase();
    let has_filter = pq.ext_filter.is_some() || pq.only_dirs || pq.only_files;

    if combined.is_empty() && !has_filter {
        return Vec::new();
    }

    let mut results: Vec<IndexQueryResult> = entries
        .par_iter()
        .filter_map(|e| {
            if pq.only_dirs && !e.is_dir {
                return None;
            }
            if pq.only_files && e.is_dir {
                return None;
            }
            if let Some(ref ext) = pq.ext_filter {
                if e.is_dir || e.ext_lower != *ext {
                    return None;
                }
            }

            let (score, matched_indices) = if combined.is_empty() {
                (0_i64, Vec::new())
            } else if e.name_lower == combined_lower {
                let len = e.name.chars().count();
                (1_000_i64, (0..len).collect())
            } else if e.name_lower.starts_with(&combined_lower) {
                let qlen = combined_lower.chars().count();
                let bonus = 500_i64 - (e.name.len().saturating_sub(combined.len()) as i64).min(120);
                (bonus, (0..qlen).collect())
            } else {
                fuzzy_score(&combined, &e.name)?
            };

            let parent_display = e
                .path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();

            Some(IndexQueryResult {
                path: e.path.clone(),
                name: e.name.clone(),
                parent_display,
                ext: e.ext_lower.clone(),
                is_dir: e.is_dir,
                size: e.size,
                score,
                matched_indices,
            })
        })
        .collect();

    results.sort_unstable_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.name.len().cmp(&b.name.len()))
            .then_with(|| a.name.cmp(&b.name))
    });
    results.truncate(max_results);
    results
}

fn write_string(w: &mut BufWriter<File>, s: &str) -> Result<(), String> {
    let bytes = s.as_bytes();
    let len = u32::try_from(bytes.len()).map_err(|_| "Path too long for index cache".to_string())?;
    w.write_all(&len.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(bytes).map_err(|e| e.to_string())?;
    Ok(())
}

fn read_string(r: &mut BufReader<File>) -> Result<String, String> {
    let mut len_buf = [0_u8; 4];
    r.read_exact(&mut len_buf).map_err(|e| e.to_string())?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > 65_536 {
        return Err("Corrupt index cache (invalid string length)".to_string());
    }
    let mut buf = vec![0_u8; len];
    r.read_exact(&mut buf).map_err(|e| e.to_string())?;
    String::from_utf8(buf).map_err(|e| e.to_string())
}

/// Persist the file index to a compact versioned binary cache file.
pub fn save_index_cache(
    entries: &[IndexedEntry],
    roots: &[PathBuf],
    cache_path: &Path,
) -> Result<(), String> {
    if let Some(parent) = cache_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Create cache dir failed: {e}"))?;
    }
    let tmp_path = cache_path.with_extension("bin.tmp");
    let file = File::create(&tmp_path).map_err(|e| format!("Create cache file failed: {e}"))?;
    let mut w = BufWriter::new(file);

    w.write_all(CACHE_MAGIC).map_err(|e| e.to_string())?;
    w.write_all(&(roots.len() as u32).to_le_bytes())
        .map_err(|e| e.to_string())?;
    for root in roots {
        write_string(&mut w, &root.to_string_lossy())?;
    }

    w.write_all(&(entries.len() as u32).to_le_bytes())
        .map_err(|e| e.to_string())?;
    for e in entries {
        let flags: u8 = if e.is_dir { 1 } else { 0 };
        w.write_all(&[flags]).map_err(|e| e.to_string())?;
        w.write_all(&e.size.to_le_bytes()).map_err(|e| e.to_string())?;
        w.write_all(&e.modified_unix.to_le_bytes())
            .map_err(|e| e.to_string())?;
        write_string(&mut w, &e.path.to_string_lossy())?;
    }
    w.flush().map_err(|e| e.to_string())?;
    drop(w);

    // Atomic-ish replace on Windows
    if cache_path.exists() {
        let _ = fs::remove_file(cache_path);
    }
    fs::rename(&tmp_path, cache_path).map_err(|e| format!("Finalize cache failed: {e}"))?;
    Ok(())
}

/// Load a previously saved binary file index cache.
pub fn load_index_cache(cache_path: &Path) -> Result<(Vec<PathBuf>, Vec<IndexedEntry>), String> {
    let file = File::open(cache_path).map_err(|e| format!("Open cache failed: {e}"))?;
    let mut r = BufReader::new(file);

    let mut magic = [0_u8; 8];
    r.read_exact(&mut magic).map_err(|e| e.to_string())?;
    if &magic != CACHE_MAGIC {
        return Err("Unsupported or corrupt index cache header".to_string());
    }

    let mut u32_buf = [0_u8; 4];
    r.read_exact(&mut u32_buf).map_err(|e| e.to_string())?;
    let roots_len = u32::from_le_bytes(u32_buf) as usize;
    let mut roots = Vec::with_capacity(roots_len.min(1024));
    for _ in 0..roots_len {
        roots.push(PathBuf::from(read_string(&mut r)?));
    }

    r.read_exact(&mut u32_buf).map_err(|e| e.to_string())?;
    let entries_len = u32::from_le_bytes(u32_buf) as usize;
    let mut entries = Vec::with_capacity(entries_len.min(500_000));
    let mut flags = [0_u8; 1];
    let mut u64_buf = [0_u8; 8];

    for _ in 0..entries_len {
        r.read_exact(&mut flags).map_err(|e| e.to_string())?;
        r.read_exact(&mut u64_buf).map_err(|e| e.to_string())?;
        let size = u64::from_le_bytes(u64_buf);
        r.read_exact(&mut u64_buf).map_err(|e| e.to_string())?;
        let modified_unix = u64::from_le_bytes(u64_buf);
        let path_str = read_string(&mut r)?;
        entries.push(make_entry(PathBuf::from(path_str), (flags[0] & 1) != 0, size, modified_unix));
    }

    Ok((roots, entries))
}

struct IndexData {
    entries: Vec<IndexedEntry>,
    roots: Vec<PathBuf>,
    last_build_ms: u64,
}

/// Fast parallel background file indexer with instant lock-read queries and binary disk cache.
pub struct FileIndex {
    data: Arc<RwLock<IndexData>>,
    indexing: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    cache_path: PathBuf,
}

impl FileIndex {
    pub fn new(cache_path: PathBuf) -> Self {
        Self {
            data: Arc::new(RwLock::new(IndexData {
                entries: Vec::new(),
                roots: Vec::new(),
                last_build_ms: 0,
            })),
            indexing: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            cache_path,
        }
    }

    /// Creates a `FileIndex` backed by the default `%APPDATA%` cache and attempts to load it.
    pub fn new_default() -> Self {
        let idx = Self::new(default_cache_path());
        let _ = idx.load_cache_from_disk();
        idx
    }

    pub fn is_indexing(&self) -> bool {
        self.indexing.load(Ordering::SeqCst)
    }

    pub fn stats(&self) -> IndexStats {
        let (total_entries, roots, last_build_ms) = match self.data.read() {
            Ok(g) => (g.entries.len(), g.roots.clone(), g.last_build_ms),
            Err(_) => (0, Vec::new(), 0),
        };
        IndexStats {
            total_entries,
            indexing: self.is_indexing(),
            roots,
            last_build_ms,
            cache_path: self.cache_path.clone(),
        }
    }

    /// Crawls `roots` in parallel using `rayon`, replaces the in-memory index, and saves cache.
    pub fn start_rebuild(&self, roots: Vec<PathBuf>, max_entries: usize, max_depth: usize) {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let data = Arc::clone(&self.data);
        let indexing = Arc::clone(&self.indexing);
        let generation = Arc::clone(&self.generation);
        let cache_path = self.cache_path.clone();
        indexing.store(true, Ordering::SeqCst);

        std::thread::Builder::new()
            .name("rg-file-indexer".to_string())
            .spawn(move || {
                let start = Instant::now();
                let mut collected = Vec::new();
                let mut frontier: Vec<PathBuf> = roots.iter().filter(|p| p.is_dir()).cloned().collect();

                for depth in 0..=max_depth {
                    if generation.load(Ordering::SeqCst) != gen
                        || frontier.is_empty()
                        || collected.len() >= max_entries
                    {
                        break;
                    }

                    let level: Vec<(Vec<IndexedEntry>, Vec<PathBuf>)> = frontier
                        .par_iter()
                        .map(|dir| {
                            let mut local_entries = Vec::new();
                            let mut next_dirs = Vec::new();
                            let Ok(rd) = fs::read_dir(dir) else {
                                return (local_entries, next_dirs);
                            };
                            for entry in rd.filter_map(Result::ok) {
                                let name = entry.file_name().to_string_lossy().into_owned();
                                if should_skip_dir(&name) {
                                    continue;
                                }
                                let p = entry.path();
                                let Ok(ft) = entry.file_type() else {
                                    continue;
                                };
                                if ft.is_symlink() {
                                    continue;
                                }
                                let is_dir = ft.is_dir();
                                let (size, modified_unix) = match entry.metadata() {
                                    Ok(m) => {
                                        let sz = if is_dir { 0 } else { m.len() };
                                        let ts = m
                                            .modified()
                                            .ok()
                                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                                            .map(|d| d.as_secs())
                                            .unwrap_or(0);
                                        (sz, ts)
                                    }
                                    Err(_) => (0, 0),
                                };
                                local_entries.push(make_entry(p.clone(), is_dir, size, modified_unix));
                                if is_dir && depth < max_depth {
                                    next_dirs.push(p);
                                }
                            }
                            (local_entries, next_dirs)
                        })
                        .collect();

                    let mut next_frontier = Vec::new();
                    for (ents, dirs) in level {
                        for e in ents {
                            if collected.len() >= max_entries {
                                break;
                            }
                            collected.push(e);
                        }
                        next_frontier.extend(dirs);
                    }
                    frontier = next_frontier;
                }

                if generation.load(Ordering::SeqCst) == gen {
                    let elapsed_ms = start.elapsed().as_millis() as u64;
                    let _ = save_index_cache(&collected, &roots, &cache_path);
                    if let Ok(mut guard) = data.write() {
                        guard.entries = collected;
                        guard.roots = roots;
                        guard.last_build_ms = elapsed_ms;
                    }
                    indexing.store(false, Ordering::SeqCst);
                }
            })
            .ok();
    }

    pub fn query(&self, query: &str, max_results: usize) -> Vec<IndexQueryResult> {
        let Ok(guard) = self.data.read() else {
            return Vec::new();
        };
        query_entries(&guard.entries, query, max_results)
    }

    pub fn load_cache_from_disk(&self) -> Result<usize, String> {
        let (roots, entries) = load_index_cache(&self.cache_path)?;
        let count = entries.len();
        if let Ok(mut guard) = self.data.write() {
            guard.roots = roots;
            guard.entries = entries;
        }
        Ok(count)
    }

    pub fn save_cache_to_disk(&self) -> Result<(), String> {
        let (roots, entries) = match self.data.read() {
            Ok(g) => (g.roots.clone(), g.entries.clone()),
            Err(_) => return Err("Index lock poisoned".to_string()),
        };
        save_index_cache(&entries, &roots, &self.cache_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let d = std::env::temp_dir().join(format!("rg_idx_test_{label}_{nanos}"));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn query_supports_prefix_fuzzy_ext_and_type() {
        let entries = vec![
            make_entry(PathBuf::from(r"C:\proj\glass_theme.rs"), false, 1024, 1),
            make_entry(PathBuf::from(r"C:\proj\glass_notes.md"), false, 200, 2),
            make_entry(PathBuf::from(r"C:\proj\glass_assets"), true, 0, 3),
            make_entry(PathBuf::from(r"C:\proj\main.rs"), false, 512, 4),
        ];

        let rs_only = query_entries(&entries, "ext:rs", 10);
        assert_eq!(rs_only.len(), 2);
        assert!(rs_only.iter().all(|r| r.ext == "rs"));

        let star_md = query_entries(&entries, "*.md", 10);
        assert_eq!(star_md.len(), 1);
        assert_eq!(star_md[0].name, "glass_notes.md");

        let dirs = query_entries(&entries, "type:dir glass", 10);
        assert_eq!(dirs.len(), 1);
        assert!(dirs[0].is_dir);

        let prefix = query_entries(&entries, "glass_t", 10);
        assert!(!prefix.is_empty());
        assert_eq!(prefix[0].name, "glass_theme.rs");
        assert!(prefix[0].score > 300);
        if prefix.len() > 1 {
            assert!(prefix[0].score > prefix[1].score);
        }

        let fuzzy = query_entries(&entries, "ext:rs gth", 10);
        assert_eq!(fuzzy.len(), 1);
        assert_eq!(fuzzy[0].name, "glass_theme.rs");
    }

    #[test]
    fn cache_round_trips_cleanly() {
        let dir = temp_dir("cache");
        let cache = dir.join("idx.bin");
        let roots = vec![PathBuf::from(r"C:\Users\Demo\Documents")];
        let entries = vec![
            make_entry(PathBuf::from(r"C:\Users\Demo\Documents\hello.rs"), false, 777, 1700),
            make_entry(PathBuf::from(r"C:\Users\Demo\Documents\notes"), true, 0, 1701),
        ];
        save_index_cache(&entries, &roots, &cache).expect("save cache");
        let (loaded_roots, loaded_entries) = load_index_cache(&cache).expect("load cache");
        assert_eq!(loaded_roots, roots);
        assert_eq!(loaded_entries.len(), 2);
        assert_eq!(loaded_entries[0].size, 777);
        assert_eq!(loaded_entries[0].ext_lower, "rs");
        assert!(loaded_entries[1].is_dir);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn background_rebuild_indexes_and_persists() {
        let dir = temp_dir("rebuild");
        let root = dir.join("tree");
        let sub = root.join("nested");
        fs::create_dir_all(&sub).unwrap();
        fs::write(root.join("alpha.rs"), b"fn a() {}").unwrap();
        fs::write(sub.join("beta_widget.rs"), b"fn b() {}").unwrap();
        fs::write(sub.join("readme.md"), b"# hi").unwrap();

        let cache = dir.join("cache.bin");
        let index = FileIndex::new(cache.clone());
        index.start_rebuild(vec![root], 10_000, 5);

        let start = Instant::now();
        while index.is_indexing() && start.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!index.is_indexing());
        assert!(cache.exists());

        let hits = index.query("ext:rs beta", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "beta_widget.rs");

        let _ = fs::remove_dir_all(&dir);
    }
}
