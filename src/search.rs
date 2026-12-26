use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

/// A fuzzy search match returned by `SearchEngine`.
#[derive(Debug, Clone)]
pub struct SearchResult {
    pub path: PathBuf,
    pub name: String,
    pub parent_display: String,
    pub is_dir: bool,
    pub size: u64,
    pub score: i64,
    pub matched_indices: Vec<usize>,
}

/// Pure-Rust case-insensitive fuzzy scorer with word-boundary and consecutive-match bonuses.
/// Returns `(score, matched_char_indices_in_target)` if `query` is a subsequence of `target`.
pub fn fuzzy_score(query: &str, target: &str) -> Option<(i64, Vec<usize>)> {
    let q_chars: Vec<char> = query.chars().flat_map(|c| c.to_lowercase()).collect();
    if q_chars.is_empty() {
        return Some((0, Vec::new()));
    }

    let t_orig: Vec<char> = target.chars().collect();
    let t_lower: Vec<char> = t_orig.iter().flat_map(|c| c.to_lowercase()).collect();
    if q_chars.len() > t_lower.len() {
        return None;
    }

    let mut matched = Vec::with_capacity(q_chars.len());
    let mut qi = 0usize;
    let mut score: i64 = 0;
    let mut prev_match: Option<usize> = None;

    for (ti, &tc) in t_lower.iter().enumerate() {
        if qi < q_chars.len() && tc == q_chars[qi] {
            matched.push(ti);
            score += 10;

            if ti == 0 {
                score += 15; // Prefix bonus
            } else {
                let prev = t_orig[ti - 1];
                let curr = t_orig[ti];
                if matches!(prev, '_' | '-' | '.' | ' ' | '/' | '\\') {
                    score += 14; // Separator boundary
                } else if prev.is_lowercase() && curr.is_uppercase() {
                    score += 12; // CamelCase boundary
                }
            }

            if let Some(pm) = prev_match {
                if ti == pm + 1 {
                    score += 16; // Consecutive bonus
                } else {
                    score -= ((ti - pm - 1) as i64).min(8);
                }
            }

            prev_match = Some(ti);
            qi += 1;
        }
    }

    if qi == q_chars.len() {
        // Prefer tighter/shorter names
        score -= (t_orig.len().saturating_sub(q_chars.len())) as i64;
        Some((score, matched))
    } else {
        None
    }
}

/// Background breadth-first fuzzy file & folder search engine.
pub struct SearchEngine {
    latest_id: Arc<AtomicU64>,
    searching: Arc<AtomicBool>,
    tx: mpsc::Sender<(u64, Vec<SearchResult>)>,
    rx: mpsc::Receiver<(u64, Vec<SearchResult>)>,
}

impl Default for SearchEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchEngine {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            latest_id: Arc::new(AtomicU64::new(0)),
            searching: Arc::new(AtomicBool::new(false)),
            tx,
            rx,
        }
    }

    pub fn is_searching(&self) -> bool {
        self.searching.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.latest_id.fetch_add(1, Ordering::SeqCst);
        self.searching.store(false, Ordering::SeqCst);
    }

    /// Launches a background BFS fuzzy search under `root`.
    /// Automatically cancels any older in-flight search.
    pub fn search(
        &self,
        root: PathBuf,
        query: String,
        max_results: usize,
        max_depth: usize,
    ) -> u64 {
        let id = self.latest_id.fetch_add(1, Ordering::SeqCst) + 1;
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            self.searching.store(false, Ordering::SeqCst);
            let _ = self.tx.send((id, Vec::new()));
            return id;
        }

        let latest = Arc::clone(&self.latest_id);
        let searching = Arc::clone(&self.searching);
        let tx = self.tx.clone();
        searching.store(true, Ordering::SeqCst);

        std::thread::spawn(move || {
            let mut results = Vec::new();
            let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
            queue.push_back((root.clone(), 0));
            let mut visited = 0usize;
            const MAX_VISITED: usize = 35_000;

            while let Some((dir, depth)) = queue.pop_front() {
                if latest.load(Ordering::SeqCst) != id || visited >= MAX_VISITED {
                    break;
                }
                let Ok(rd) = std::fs::read_dir(&dir) else {
                    continue;
                };

                for entry in rd.filter_map(Result::ok) {
                    if latest.load(Ordering::SeqCst) != id || visited >= MAX_VISITED {
                        break;
                    }
                    visited += 1;

                    let name = entry.file_name().to_string_lossy().into_owned();
                    // Skip heavy VCS/build caches unless explicitly searched
                    if matches!(name.as_str(), ".git" | "node_modules" | "target" | "$Recycle.Bin") {
                        continue;
                    }

                    let path = entry.path();
                    let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);

                    if let Some((score, matched_indices)) = fuzzy_score(&trimmed, &name) {
                        let size = if is_dir {
                            0
                        } else {
                            entry.metadata().map(|m| m.len()).unwrap_or(0)
                        };
                        let parent_display = path
                            .parent()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        results.push(SearchResult {
                            path: path.clone(),
                            name,
                            parent_display,
                            is_dir,
                            size,
                            score,
                            matched_indices,
                        });
                    }

                    if is_dir && depth < max_depth {
                        queue.push_back((path, depth + 1));
                    }
                }
            }

            if latest.load(Ordering::SeqCst) == id {
                results.sort_unstable_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
                results.truncate(max_results);
                searching.store(false, Ordering::SeqCst);
                let _ = tx.send((id, results));
            }
        });

        id
    }

    /// Non-blocking poll for the newest completed search results.
    pub fn poll(&self) -> Option<(u64, Vec<SearchResult>)> {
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
    fn fuzzy_scoring_ranks_tight_matches_higher() {
        let (s1, idx1) = fuzzy_score("fse", "fs_engine.rs").expect("should match");
        let (s2, _) = fuzzy_score("fse", "some_far_away_file_system_example.rs").expect("should match");
        assert!(s1 > s2, "tight match {s1} should beat loose match {s2}");
        assert_eq!(idx1, vec![0, 1, 3]);
    }

    #[test]
    fn fuzzy_no_match() {
        assert!(fuzzy_score("xyz", "fs_engine.rs").is_none());
    }
}
