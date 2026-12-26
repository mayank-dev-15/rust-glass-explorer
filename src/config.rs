use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Visual layout mode for the file pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    List,
    Grid,
    SplitPreview,
}

impl Default for ViewMode {
    fn default() -> Self {
        Self::List
    }
}

/// Column used to sort directory entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortBy {
    Name,
    Size,
    Modified,
    Extension,
}

impl Default for SortBy {
    fn default() -> Self {
        Self::Name
    }
}

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortOrder {
    Ascending,
    Descending,
}

impl Default for SortOrder {
    fn default() -> Self {
        Self::Ascending
    }
}

/// Glass material preset for the window & UI surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GlassPreset {
    Obsidian,
    Acrylic,
    Mica,
    Crystal,
}

impl Default for GlassPreset {
    fn default() -> Self {
        Self::Obsidian
    }
}

/// A user-pinned folder bookmark in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub name: String,
    pub path: PathBuf,
}

/// A pinned application for the Standalone Glass Shell Dock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedApp {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub icon_hint: String,
}

/// Persistent user configuration for Rust-Glass Explorer.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub bookmarks: Vec<Bookmark>,
    pub pinned_apps: Vec<PinnedApp>,
    pub view_mode: ViewMode,
    pub sort_by: SortBy,
    pub sort_order: SortOrder,
    pub show_hidden: bool,
    pub dual_pane: bool,
    pub dock_enabled: bool,
    pub glass_preset: GlassPreset,
    pub glass_opacity: f32,
    pub last_paths: Vec<PathBuf>,
    pub recent_paths: Vec<PathBuf>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut bookmarks = Vec::new();
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let home = PathBuf::from(&profile);
            for (label, sub) in [
                ("Home", ""),
                ("Desktop", "Desktop"),
                ("Documents", "Documents"),
                ("Downloads", "Downloads"),
                ("Pictures", "Pictures"),
                ("Music", "Music"),
                ("Videos", "Videos"),
            ] {
                let p = if sub.is_empty() {
                    home.clone()
                } else {
                    home.join(sub)
                };
                if p.exists() {
                    bookmarks.push(Bookmark {
                        name: label.to_string(),
                        path: p,
                    });
                }
            }
        }

        let pinned_apps = vec![
            PinnedApp {
                name: "Terminal".to_string(),
                path: "powershell.exe".to_string(),
                args: vec![],
                icon_hint: "terminal".to_string(),
            },
            PinnedApp {
                name: "Notepad".to_string(),
                path: "notepad.exe".to_string(),
                args: vec![],
                icon_hint: "edit".to_string(),
            },
            PinnedApp {
                name: "Explorer".to_string(),
                path: "explorer.exe".to_string(),
                args: vec![],
                icon_hint: "folder".to_string(),
            },
            PinnedApp {
                name: "Task Mgr".to_string(),
                path: "taskmgr.exe".to_string(),
                args: vec![],
                icon_hint: "activity".to_string(),
            },
        ];

        Self {
            bookmarks,
            pinned_apps,
            view_mode: ViewMode::List,
            sort_by: SortBy::Name,
            sort_order: SortOrder::Ascending,
            show_hidden: false,
            dual_pane: false,
            dock_enabled: true,
            glass_preset: GlassPreset::Obsidian,
            glass_opacity: 0.86,
            last_paths: Vec::new(),
            recent_paths: Vec::new(),
        }
    }
}

impl AppConfig {
    /// Returns the path to `%APPDATA%\rust-glass-explorer\config.json`.
    pub fn config_path() -> PathBuf {
        if let Ok(appdata) = std::env::var("APPDATA") {
            PathBuf::from(appdata)
                .join("rust-glass-explorer")
                .join("config.json")
        } else {
            PathBuf::from("rust-glass-explorer-config.json")
        }
    }

    /// Loads config from disk, falling back to defaults if missing or invalid.
    pub fn load() -> Self {
        let path = Self::config_path();
        Self::load_from(&path)
    }

    /// Loads config from a specific path, falling back to defaults if missing or invalid.
    pub fn load_from(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// Persists config to disk as pretty JSON.
    pub fn save(&self) -> Result<(), String> {
        let path = Self::config_path();
        self.save_to(&path)
    }

    /// Persists config to a specific path as pretty JSON.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create config dir: {e}"))?;
            }
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize config: {e}"))?;
        std::fs::write(path, json).map_err(|e| format!("Failed to write config: {e}"))
    }

    /// Adds a bookmark if the path is not already bookmarked.
    pub fn add_bookmark(&mut self, name: impl Into<String>, path: PathBuf) {
        if !self.bookmarks.iter().any(|b| b.path == path) {
            self.bookmarks.push(Bookmark {
                name: name.into(),
                path,
            });
        }
    }

    /// Removes any bookmark matching `path`.
    pub fn remove_bookmark(&mut self, path: &Path) {
        self.bookmarks.retain(|b| b.path != path);
    }

    /// Pushes a path to the front of `recent_paths` (deduplicated, max 20).
    pub fn push_recent(&mut self, path: PathBuf) {
        self.recent_paths.retain(|p| p != &path);
        self.recent_paths.insert(0, path);
        self.recent_paths.truncate(20);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip() {
        let tmp = std::env::temp_dir().join("rust_glass_explorer_test_cfg.json");
        let _ = std::fs::remove_file(&tmp);

        let mut cfg = AppConfig::default();
        cfg.view_mode = ViewMode::SplitPreview;
        cfg.dual_pane = true;
        cfg.show_hidden = true;
        cfg.add_bookmark("Temp", std::env::temp_dir());
        cfg.save_to(&tmp).expect("save config");

        let loaded = AppConfig::load_from(&tmp);
        assert_eq!(loaded.view_mode, ViewMode::SplitPreview);
        assert!(loaded.dual_pane);
        assert!(loaded.show_hidden);
        assert!(loaded.bookmarks.iter().any(|b| b.name == "Temp"));

        let _ = std::fs::remove_file(&tmp);
    }
}
