//! Main Rust-Glass Suite: Unified Windows Shell Replacement combining Explorer (with inline
//! archive browsing, Quick Look, Batch Rename, Instant Indexed Search, Yazi-style nav),
//! Task Manager, Disk Cleaner, Launchpad, Dynamic Island, and Desktop Shell Mode.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use egui::{
    Align, Color32, CornerRadius, Key, Layout, Pos2, Rect, RichText, Sense, TextEdit, Vec2,
    ViewportCommand,
};

use crate::actions::{
    copy_path_to_clipboard, create_file, create_folder, delete_items, open_in_system_explorer,
    open_item, open_terminal, open_with_dialog, paste_items, rename_item, show_properties_dialog,
    ClipboardOp, FileClipboard,
};
use crate::animations::{stagger_progress, Spring, SpringRect};
use crate::archive::{
    compression_method_label, extract_archive_async, is_archive_path, list_archive,
    list_entries_in_dir, ArchiveEntry, ArchiveInfo,
};
use crate::config::{AppConfig, GlassPreset, SortBy, SortOrder, ViewMode};
use crate::desktop_widgets::{
    entries_from_start_menu, DesktopWidgetOutput, DesktopWidgets, LaunchpadEntry,
};
use crate::disk_cleaner::{
    default_targets, empty_recycle_bin, query_recycle_bin, CleanCategory, CleanReport, CleanTarget,
    DiskCleanerEngine, LargeItem,
};
use crate::dynamic_island::{DynamicIsland, IslandAction, IslandModeTarget, IslandTelemetry};
use crate::fs_engine::{
    enumerate_drives, format_bytes, sort_entries, DirLoader, DriveInfo, EntryKind, FileEntry,
};
use crate::fs_watcher::DirWatcher;
use crate::glass_theme::{
    apply_egui_glass_style, apply_win32_dwm_glass, draw_battery_glyph, draw_frosted_backdrop,
    draw_glass_panel, draw_glow_pill, draw_liquid_glass_panel, draw_ring_gauge, draw_sparkline,
    draw_storage_bar, GlassPalette, GlassStyle,
};
use crate::icons::{draw_icon, icon_button, icon_label_button, Icon};
use crate::win_ops::quick_access_folders;
use crate::index_search::{default_index_roots, FileIndex, IndexQueryResult};
use crate::preview::PreviewPane;
use crate::search::{fuzzy_score, SearchEngine, SearchResult};
use crate::shell_dock::{DockOutput, ShellDock};
use crate::task_manager::{
    kill_process, sort_processes, ProcessSortBy, TaskMonitor, TaskSnapshot,
};
use crate::win_icons::WinIconCache;
use crate::win_shell::{read_winlogon_shell_status, WinlogonShellStatus};

/// Unified suite modes reachable via Ctrl+1..5, Toolbar, Dock, Dynamic Island, or CLI flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuiteMode {
    Files,
    Tasks,
    Cleaner,
    Launchpad,
    Desktop,
}

impl SuiteMode {
    pub fn to_island(self) -> IslandModeTarget {
        match self {
            Self::Files => IslandModeTarget::Files,
            Self::Tasks => IslandModeTarget::Tasks,
            Self::Cleaner => IslandModeTarget::Cleaner,
            Self::Launchpad => IslandModeTarget::Launchpad,
            Self::Desktop => IslandModeTarget::Desktop,
        }
    }

    pub fn from_island(target: IslandModeTarget) -> Self {
        match target {
            IslandModeTarget::Files => Self::Files,
            IslandModeTarget::Tasks => Self::Tasks,
            IslandModeTarget::Cleaner => Self::Cleaner,
            IslandModeTarget::Launchpad => Self::Launchpad,
            IslandModeTarget::Desktop => Self::Desktop,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Tasks => "Tasks",
            Self::Cleaner => "Cleaner",
            Self::Launchpad => "Launchpad",
            Self::Desktop => "Desktop",
        }
    }
}

/// CLI startup options parsed by `main.rs`.
#[derive(Debug, Clone, Copy)]
pub struct StartupOptions {
    pub mode: SuiteMode,
    pub start_desktop_shell: bool,
    pub start_standalone_dock: bool,
}

impl Default for StartupOptions {
    fn default() -> Self {
        Self {
            mode: SuiteMode::Files,
            start_desktop_shell: false,
            start_standalone_dock: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneLocation {
    ThisPc,
    Dir(PathBuf),
    Archive {
        archive_path: PathBuf,
        inner_dir: String,
    },
}

impl PaneLocation {
    pub fn title(&self) -> String {
        match self {
            Self::ThisPc => "This PC".to_string(),
            Self::Dir(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| p.display().to_string()),
            Self::Archive {
                archive_path,
                inner_dir,
            } => {
                if !inner_dir.is_empty() {
                    inner_dir
                        .trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or(inner_dir)
                        .to_string()
                } else {
                    archive_path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "Archive".to_string())
                }
            }
        }
    }
}

pub struct TabState {
    pub location: PaneLocation,
    pub back_stack: Vec<PaneLocation>,
    pub forward_stack: Vec<PaneLocation>,
    pub entries: Vec<FileEntry>,
    pub archive_info: Option<ArchiveInfo>,
    pub archive_view_entries: Vec<ArchiveEntry>,
    pub selected: HashSet<usize>,
    pub focused_idx: Option<usize>,
    pub loader: DirLoader,
    pub pending_req_id: Option<u64>,
    pub loading: bool,
    pub total_files: usize,
    pub total_dirs: usize,
    pub total_size: u64,
    pub elapsed_ms: u64,
    pub error: Option<String>,
    pub stagger_elapsed: f32,
    pub selection_spring: SpringRect,
    pub scroll_to_focused: bool,
}

impl TabState {
    pub fn new(
        location: PaneLocation,
        show_hidden: bool,
        sort_by: SortBy,
        sort_order: SortOrder,
    ) -> Self {
        let mut tab = Self {
            location,
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            entries: Vec::new(),
            archive_info: None,
            archive_view_entries: Vec::new(),
            selected: HashSet::new(),
            focused_idx: None,
            loader: DirLoader::new(),
            pending_req_id: None,
            loading: false,
            total_files: 0,
            total_dirs: 0,
            total_size: 0,
            elapsed_ms: 0,
            error: None,
            stagger_elapsed: 0.0,
            selection_spring: SpringRect::new(),
            scroll_to_focused: false,
        };
        tab.load_current(show_hidden, sort_by, sort_order);
        tab
    }

    pub fn navigate(
        &mut self,
        dest: PaneLocation,
        show_hidden: bool,
        sort_by: SortBy,
        sort_order: SortOrder,
    ) {
        if self.location == dest {
            self.load_current(show_hidden, sort_by, sort_order);
            return;
        }
        // Keep cached archive info when navigating within the same archive
        let same_archive = matches!(
            (&self.location, &dest),
            (
                PaneLocation::Archive { archive_path: a, .. },
                PaneLocation::Archive { archive_path: b, .. }
            ) if a == b
        );
        if !same_archive {
            self.archive_info = None;
        }
        self.back_stack.push(self.location.clone());
        self.forward_stack.clear();
        self.location = dest;
        self.load_current(show_hidden, sort_by, sort_order);
    }

    pub fn go_back(&mut self, show_hidden: bool, sort_by: SortBy, sort_order: SortOrder) {
        if let Some(prev) = self.back_stack.pop() {
            self.forward_stack.push(self.location.clone());
            self.location = prev;
            self.load_current(show_hidden, sort_by, sort_order);
        }
    }

    pub fn go_forward(&mut self, show_hidden: bool, sort_by: SortBy, sort_order: SortOrder) {
        if let Some(next) = self.forward_stack.pop() {
            self.back_stack.push(self.location.clone());
            self.location = next;
            self.load_current(show_hidden, sort_by, sort_order);
        }
    }

    pub fn go_up(&mut self, show_hidden: bool, sort_by: SortBy, sort_order: SortOrder) {
        match self.location.clone() {
            PaneLocation::ThisPc => {}
            PaneLocation::Dir(p) => {
                if let Some(parent) = p.parent() {
                    self.navigate(
                        PaneLocation::Dir(parent.to_path_buf()),
                        show_hidden,
                        sort_by,
                        sort_order,
                    );
                } else {
                    self.navigate(PaneLocation::ThisPc, show_hidden, sort_by, sort_order);
                }
            }
            PaneLocation::Archive {
                archive_path,
                inner_dir,
            } => {
                let trimmed = inner_dir.trim_end_matches('/');
                if trimmed.is_empty() {
                    let parent = archive_path
                        .parent()
                        .map(Path::to_path_buf)
                        .map(PaneLocation::Dir)
                        .unwrap_or(PaneLocation::ThisPc);
                    self.navigate(parent, show_hidden, sort_by, sort_order);
                } else {
                    let next_inner = match trimmed.rsplit_once('/') {
                        Some((prefix, _)) => format!("{prefix}/"),
                        None => String::new(),
                    };
                    self.navigate(
                        PaneLocation::Archive {
                            archive_path,
                            inner_dir: next_inner,
                        },
                        show_hidden,
                        sort_by,
                        sort_order,
                    );
                }
            }
        }
    }

    pub fn load_current(&mut self, show_hidden: bool, sort_by: SortBy, sort_order: SortOrder) {
        self.selected.clear();
        self.focused_idx = None;
        self.selection_spring.initialized = false;
        self.error = None;
        self.archive_view_entries.clear();

        match self.location.clone() {
            PaneLocation::ThisPc => {
                self.entries.clear();
                self.archive_info = None;
                self.loading = false;
                self.pending_req_id = None;
                self.stagger_elapsed = 0.0;
            }
            PaneLocation::Dir(path) => {
                self.archive_info = None;
                let id = self
                    .loader
                    .request_load(path, show_hidden, sort_by, sort_order);
                self.pending_req_id = Some(id);
                self.loading = true;
            }
            PaneLocation::Archive {
                archive_path,
                inner_dir,
            } => {
                let t0 = Instant::now();
                let need_parse = self
                    .archive_info
                    .as_ref()
                    .map(|info| info.path != archive_path)
                    .unwrap_or(true);
                if need_parse {
                    match list_archive(&archive_path) {
                        Ok(info) => self.archive_info = Some(info),
                        Err(e) => {
                            self.archive_info = None;
                            self.entries.clear();
                            self.error = Some(format!("Failed to read archive: {e}"));
                            self.loading = false;
                            return;
                        }
                    }
                }
                if let Some(info) = &self.archive_info {
                    let children = list_entries_in_dir(info, &inner_dir);
                    let mut dirs = 0usize;
                    let mut files = 0usize;
                    let mut total = 0u64;
                    self.entries = children
                        .iter()
                        .map(|ae| {
                            if ae.is_dir {
                                dirs += 1;
                            } else {
                                files += 1;
                                total += ae.uncompressed_size;
                            }
                            let ext = if ae.is_dir {
                                String::new()
                            } else {
                                Path::new(&ae.name)
                                    .extension()
                                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
                                    .unwrap_or_default()
                            };
                            FileEntry {
                                name: ae.name.clone(),
                                name_lower: ae.name.to_lowercase(),
                                path: archive_path.join(&ae.path),
                                kind: if ae.is_dir {
                                    EntryKind::Directory
                                } else {
                                    EntryKind::File
                                },
                                size: ae.uncompressed_size,
                                modified: None,
                                modified_str: ae.mod_time_str.clone(),
                                extension: ext,
                                is_hidden: false,
                                is_readonly: true,
                                is_system: false,
                            }
                        })
                        .collect();
                    self.archive_view_entries = children;
                    self.total_dirs = dirs;
                    self.total_files = files;
                    self.total_size = total;
                    self.elapsed_ms = t0.elapsed().as_millis() as u64;
                    self.loading = false;
                    self.pending_req_id = None;
                    self.stagger_elapsed = 0.0;
                    if !self.entries.is_empty() {
                        self.focused_idx = Some(0);
                        self.selected.insert(0);
                    }
                }
            }
        }
    }

    pub fn poll(&mut self, dt: f32) -> bool {
        let mut animating = false;
        if self.stagger_elapsed < 1.0 {
            self.stagger_elapsed += dt;
            animating = true;
        }
        if self.selection_spring.step(dt) {
            animating = true;
        }
        if let Some((id, snap)) = self.loader.poll() {
            if self.pending_req_id == Some(id) {
                self.loading = false;
                self.pending_req_id = None;
                self.entries = snap.entries;
                self.total_files = snap.total_files;
                self.total_dirs = snap.total_dirs;
                self.total_size = snap.total_size;
                self.elapsed_ms = snap.elapsed_ms;
                self.error = snap.error;
                self.stagger_elapsed = 0.0;
                if !self.entries.is_empty() {
                    self.focused_idx = Some(0);
                    self.selected.insert(0);
                }
                animating = true;
            }
        }
        animating
    }
}

pub struct PaneState {
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    pub preview: PreviewPane,
    pub editing_path: bool,
    pub path_input: String,
    pub tab_pill_spring: SpringRect,
}

impl PaneState {
    pub fn new(initial: PaneLocation, cfg: &AppConfig) -> Self {
        let tab = TabState::new(initial, cfg.show_hidden, cfg.sort_by, cfg.sort_order);
        Self {
            tabs: vec![tab],
            active_tab: 0,
            preview: PreviewPane::new(),
            editing_path: false,
            path_input: String::new(),
            tab_pill_spring: SpringRect::new(),
        }
    }

    pub fn active(&self) -> &TabState {
        &self.tabs[self.active_tab.min(self.tabs.len() - 1)]
    }

    pub fn active_mut(&mut self) -> &mut TabState {
        let idx = self.active_tab.min(self.tabs.len() - 1);
        &mut self.tabs[idx]
    }
}

#[derive(Debug, Clone)]
enum PaletteCommand {
    SwitchMode(SuiteMode),
    ToggleDualPane,
    ToggleSidebar,
    ToggleHidden,
    ToggleDockBar,
    ToggleStandaloneDock,
    CycleGlassStyle,
    SetViewMode(ViewMode),
    NewFolder,
    BatchRename,
    QuickLook,
    OpenTerminal,
    OpenShellSettings,
    RebuildIndex,
    GoThisPc,
    ShowShortcuts,
}

impl PaletteCommand {
    fn all() -> Vec<(&'static str, &'static str, PaletteCommand)> {
        vec![
            (
                "Mode: Files Explorer",
                "Ctrl+1 — Browse files, archives, and dual panes",
                PaletteCommand::SwitchMode(SuiteMode::Files),
            ),
            (
                "Mode: Task Manager",
                "Ctrl+2 — Live CPU/RAM sparklines & process manager",
                PaletteCommand::SwitchMode(SuiteMode::Tasks),
            ),
            (
                "Mode: Disk Cleaner",
                "Ctrl+3 — Safe cleanup targets & largest items analyzer",
                PaletteCommand::SwitchMode(SuiteMode::Cleaner),
            ),
            (
                "Mode: Launchpad",
                "Ctrl+4 — Full-screen searchable app grid",
                PaletteCommand::SwitchMode(SuiteMode::Launchpad),
            ),
            (
                "Mode: Desktop Shell",
                "Ctrl+5 — Menu Bar + Dynamic Island + Widgets + Dock",
                PaletteCommand::SwitchMode(SuiteMode::Desktop),
            ),
            (
                "Quick Look Preview",
                "Space — Modal preview for code, images, and archives",
                PaletteCommand::QuickLook,
            ),
            (
                "Batch Rename Selected",
                "Ctrl+R — Prefix, suffix, find/replace, numbering",
                PaletteCommand::BatchRename,
            ),
            (
                "View: List Mode",
                "Switch active pane to List view",
                PaletteCommand::SetViewMode(ViewMode::List),
            ),
            (
                "View: Grid Mode",
                "Switch active pane to Grid tiles",
                PaletteCommand::SetViewMode(ViewMode::Grid),
            ),
            (
                "View: Split Preview",
                "Show live side preview pane",
                PaletteCommand::SetViewMode(ViewMode::SplitPreview),
            ),
            (
                "Layout: Toggle Dual Pane",
                "Ctrl+\\ — Side-by-side dual explorer panes",
                PaletteCommand::ToggleDualPane,
            ),
            (
                "Layout: Toggle Sidebar",
                "Ctrl+B — Collapse or expand navigation drawer",
                PaletteCommand::ToggleSidebar,
            ),
            (
                "Dock: Toggle Glass Dock Strip",
                "Ctrl+D — Show or hide bottom dock",
                PaletteCommand::ToggleDockBar,
            ),
            (
                "Shell: Standalone Glass Dock",
                "Morph window into floating Glass Shell Dock",
                PaletteCommand::ToggleStandaloneDock,
            ),
            (
                "Shell: Settings & Winlogon Guide",
                "Read-only Winlogon status & safe switching guide",
                PaletteCommand::OpenShellSettings,
            ),
            (
                "Index: Rebuild Search Index",
                "Rescan user directories for instant Ctrl+K search",
                PaletteCommand::RebuildIndex,
            ),
            (
                "Theme: Cycle Glass Material",
                "Obsidian Acrylic / Mica Dark / Tabbed Mica / Frosted",
                PaletteCommand::CycleGlassStyle,
            ),
            (
                "File: New Folder",
                "Ctrl+Shift+N — Create directory here",
                PaletteCommand::NewFolder,
            ),
            (
                "File: Toggle Hidden Items",
                "Show or hide hidden/system files",
                PaletteCommand::ToggleHidden,
            ),
            (
                "Go: This PC & Drives",
                "View mounted drives and storage bars",
                PaletteCommand::GoThisPc,
            ),
            (
                "Tools: Open Terminal Here",
                "Launch Windows Terminal / PowerShell",
                PaletteCommand::OpenTerminal,
            ),
            (
                "Help: Keyboard Shortcuts",
                "? — View all keyboard shortcuts",
                PaletteCommand::ShowShortcuts,
            ),
        ]
    }
}

#[derive(Debug, Clone)]
struct BatchRenameState {
    pane: usize,
    targets: Vec<PathBuf>,
    find: String,
    replace: String,
    prefix: String,
    suffix: String,
    add_numbering: bool,
    start_num: usize,
}

impl BatchRenameState {
    fn compute_new_name(&self, original: &str, idx: usize) -> String {
        let path = Path::new(original);
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| original.to_string());
        let ext = path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();

        let mut new_stem = if !self.find.is_empty() {
            stem.replace(&self.find, &self.replace)
        } else {
            stem
        };
        if self.add_numbering {
            new_stem = format!("{new_stem}_{:02}", self.start_num + idx);
        }
        format!("{}{}{}{}", self.prefix, new_stem, self.suffix, ext)
    }
}

#[derive(Debug, Clone)]
enum ModalPrompt {
    None,
    NewFolder { pane: usize, name: String },
    NewFile { pane: usize, name: String },
    Rename { pane: usize, target: PathBuf, name: String },
    BatchRename(BatchRenameState),
    ConfirmKillProcess { pid: u32, name: String },
    ConfirmClean,
    ConfirmEmptyRecycleBin,
}

pub struct GlassExplorerApp {
    pub config: AppConfig,
    pub glass_style: GlassStyle,
    pub suite_mode: SuiteMode,
    pub previous_mode: SuiteMode,
    pub panes: [PaneState; 2],
    pub active_pane: usize,
    pub drives: Vec<DriveInfo>,
    pub drive_bar_springs: Vec<Spring>,
    pub clipboard: FileClipboard,

    // Animations & layout springs
    pub sidebar_open: bool,
    pub sidebar_spring: Spring,
    pub dual_pane_spring: Spring,
    pub palette_open: bool,
    pub palette_spring: Spring,
    pub shortcuts_open: bool,
    pub shell_settings_open: bool,
    pub quick_look_open: bool,
    pub quick_look_preview: PreviewPane,

    // Yazi-style chord tracking (`gg`)
    pending_g_at: Option<Instant>,

    // Ctrl+K Command + Instant Indexed Search + Fallback BFS
    pub palette_query: String,
    pub palette_last_searched: String,
    pub palette_results: Vec<SearchResult>,
    pub palette_index_results: Vec<IndexQueryResult>,
    pub palette_selected: usize,
    pub palette_req_id: Option<u64>,
    pub search_engine: SearchEngine,
    pub file_index: FileIndex,

    // Task Manager module
    pub task_monitor: TaskMonitor,
    pub task_snapshot: TaskSnapshot,
    pub task_filter: String,
    pub task_sort_by: ProcessSortBy,
    pub task_sort_asc: bool,
    pub task_selected_pid: Option<u32>,
    last_task_poll: Instant,

    // Disk Cleaner module
    pub cleaner_engine: DiskCleanerEngine,
    pub cleaner_targets: Vec<CleanTarget>,
    pub cleaner_initialized: bool,
    pub cleaner_last_report: Option<CleanReport>,
    pub cleaner_analyze_path: String,
    pub cleaner_large_items: Vec<LargeItem>,
    pub cleaner_large_root: Option<PathBuf>,
    pub recycle_bin_info: (u64, u64),

    // Background archive extraction receiver
    extract_rx: Option<Receiver<Result<PathBuf, String>>>,

    // Dynamic Island & Desktop Widgets & Launchpad
    pub dynamic_island: DynamicIsland,
    pub desktop_widgets: DesktopWidgets,
    pub launchpad_entries: Vec<LaunchpadEntry>,

    // Shell Dock & Win32 helpers
    pub shell_dock: ShellDock,
    pub icon_cache: WinIconCache,
    pub watcher: DirWatcher,
    pub winlogon_status: WinlogonShellStatus,
    pub dwm_dirty: bool,
    pub last_frame_time: Instant,

    // Modals & status toast
    modal: ModalPrompt,
    status_toast: Option<(String, Color32, Instant)>,
}

impl GlassExplorerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::new_with_options(cc, StartupOptions::default())
    }

    pub fn new_with_options(cc: &eframe::CreationContext<'_>, opts: StartupOptions) -> Self {
        let config = AppConfig::load();
        let glass_style = match config.glass_preset {
            GlassPreset::Obsidian | GlassPreset::Acrylic => GlassStyle::ObsidianAcrylic,
            GlassPreset::Mica => GlassStyle::MicaDark,
            GlassPreset::Crystal => GlassStyle::TabbedMica,
        };
        apply_egui_glass_style(&cc.egui_ctx, glass_style);

        let left_start = config
            .last_paths
            .first()
            .filter(|p| p.exists())
            .cloned()
            .map(PaneLocation::Dir)
            .unwrap_or(PaneLocation::ThisPc);
        let right_start = config
            .last_paths
            .get(1)
            .filter(|p| p.exists())
            .cloned()
            .map(PaneLocation::Dir)
            .unwrap_or_else(|| {
                std::env::var("USERPROFILE")
                    .map(|p| PaneLocation::Dir(PathBuf::from(p)))
                    .unwrap_or(PaneLocation::ThisPc)
            });

        let drives = enumerate_drives();
        let drive_bar_springs = drives
            .iter()
            .map(|d| {
                let mut s = Spring::smooth(0.0);
                s.set_target(d.used_fraction());
                s
            })
            .collect();

        let mut shell_dock = ShellDock::new();
        shell_dock.pinned_folders = config
            .bookmarks
            .iter()
            .take(8)
            .map(|b| (b.name.clone(), b.path.clone()))
            .collect();
        shell_dock.desktop_mode = opts.start_desktop_shell || opts.mode == SuiteMode::Desktop;
        shell_dock.standalone_mode = opts.start_standalone_dock;

        let launchpad_entries = entries_from_start_menu(&shell_dock.start_apps);

        let mut desktop_widgets = DesktopWidgets::new();
        desktop_widgets.load_notes();
        desktop_widgets.set_launchpad_open(opts.mode == SuiteMode::Launchpad);

        // Background file index: load cache if present, else kick off initial build
        let file_index = FileIndex::new_default();
        let loaded_count = file_index.load_cache_from_disk().unwrap_or(0);
        if loaded_count == 0 {
            file_index.start_rebuild(default_index_roots(), 60_000, 6);
        }

        let task_monitor = TaskMonitor::new(1000, 60);
        let task_snapshot = task_monitor.latest();

        let cleaner_analyze_path = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into());
        let recycle_bin_info = query_recycle_bin();

        let dual_pane = config.dual_pane;
        let mut app = Self {
            panes: [
                PaneState::new(left_start, &config),
                PaneState::new(right_start, &config),
            ],
            active_pane: 0,
            drives,
            drive_bar_springs,
            clipboard: FileClipboard::default(),
            sidebar_open: true,
            sidebar_spring: Spring::smooth(1.0),
            dual_pane_spring: Spring::smooth(if dual_pane { 1.0 } else { 0.0 }),
            palette_open: false,
            palette_spring: Spring::snappy(0.0),
            shortcuts_open: false,
            shell_settings_open: false,
            quick_look_open: false,
            quick_look_preview: PreviewPane::new(),
            pending_g_at: None,
            palette_query: String::new(),
            palette_last_searched: String::new(),
            palette_results: Vec::new(),
            palette_index_results: Vec::new(),
            palette_selected: 0,
            palette_req_id: None,
            search_engine: SearchEngine::new(),
            file_index,
            task_monitor,
            task_snapshot,
            task_filter: String::new(),
            task_sort_by: ProcessSortBy::Memory,
            task_sort_asc: false,
            task_selected_pid: None,
            last_task_poll: Instant::now(),
            cleaner_engine: DiskCleanerEngine::new(),
            cleaner_targets: default_targets(),
            cleaner_initialized: false,
            cleaner_last_report: None,
            cleaner_analyze_path,
            cleaner_large_items: Vec::new(),
            cleaner_large_root: None,
            recycle_bin_info,
            extract_rx: None,
            dynamic_island: DynamicIsland::new(),
            desktop_widgets,
            launchpad_entries,
            shell_dock,
            icon_cache: WinIconCache::new(),
            watcher: DirWatcher::new(),
            winlogon_status: read_winlogon_shell_status(),
            glass_style,
            suite_mode: opts.mode,
            previous_mode: if opts.mode == SuiteMode::Launchpad {
                SuiteMode::Files
            } else {
                opts.mode
            },
            config,
            dwm_dirty: true,
            last_frame_time: Instant::now(),
            modal: ModalPrompt::None,
            status_toast: None,
        };

        if opts.mode == SuiteMode::Cleaner {
            app.ensure_cleaner_scanned();
        }
        app
    }

    fn set_toast(&mut self, msg: impl Into<String>, color: Color32) {
        let text = msg.into();
        self.dynamic_island.show_toast(text.clone(), color, 3.0);
        self.status_toast = Some((text, color, Instant::now()));
    }

    fn switch_mode(&mut self, ctx: &egui::Context, next: SuiteMode) {
        if self.suite_mode != next {
            if self.suite_mode != SuiteMode::Launchpad {
                self.previous_mode = self.suite_mode;
            }
            self.suite_mode = next;
        }
        if self.shell_dock.standalone_mode && next != SuiteMode::Desktop {
            self.shell_dock.standalone_mode = false;
            ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(1280.0, 800.0)));
            self.dwm_dirty = true;
        }
        match next {
            SuiteMode::Desktop => {
                self.shell_dock.desktop_mode = true;
                self.desktop_widgets.set_launchpad_open(false);
                ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
                ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
                self.dwm_dirty = true;
            }
            SuiteMode::Launchpad => {
                self.desktop_widgets.set_launchpad_open(true);
            }
            SuiteMode::Cleaner => {
                self.desktop_widgets.set_launchpad_open(false);
                self.ensure_cleaner_scanned();
            }
            SuiteMode::Tasks => {
                self.desktop_widgets.set_launchpad_open(false);
                self.task_monitor.request_refresh();
            }
            SuiteMode::Files => {
                self.shell_dock.desktop_mode = false;
                self.desktop_widgets.set_launchpad_open(false);
                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
                self.dwm_dirty = true;
            }
        }
    }

    fn ensure_cleaner_scanned(&mut self) {
        if !self.cleaner_initialized && !self.cleaner_engine.is_busy() {
            self.cleaner_initialized = true;
            self.recycle_bin_info = query_recycle_bin();
            self.cleaner_engine.start_scan(self.cleaner_targets.clone());
        }
    }

    fn refresh_drives(&mut self) {
        self.drives = enumerate_drives();
        self.drive_bar_springs = self
            .drives
            .iter()
            .map(|d| {
                let mut s = Spring::smooth(0.0);
                s.set_target(d.used_fraction());
                s
            })
            .collect();
    }

    fn toggle_standalone_dock(&mut self, ctx: &egui::Context) {
        self.shell_dock.standalone_mode = !self.shell_dock.standalone_mode;
        if self.shell_dock.standalone_mode {
            self.shell_dock.desktop_mode = false;
            ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(840.0, 84.0)));
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(1280.0, 800.0)));
        }
        self.dwm_dirty = true;
    }

    fn cycle_glass_style(&mut self, ctx: &egui::Context) {
        self.glass_style = self.glass_style.next();
        self.config.glass_preset = match self.glass_style {
            GlassStyle::ObsidianAcrylic => GlassPreset::Obsidian,
            GlassStyle::MicaDark => GlassPreset::Mica,
            GlassStyle::TabbedMica => GlassPreset::Crystal,
            GlassStyle::FrostedSlate => GlassPreset::Acrylic,
        };
        apply_egui_glass_style(ctx, self.glass_style);
        self.dwm_dirty = true;
        self.set_toast(
            format!("Glass: {}", self.glass_style.label()),
            GlassPalette::ACCENT_CYAN,
        );
    }

    fn handle_island_action(&mut self, ctx: &egui::Context, act: IslandAction) {
        match act {
            IslandAction::None | IslandAction::TogglePinExpand => {}
            IslandAction::SwitchMode(target) => {
                self.switch_mode(ctx, SuiteMode::from_island(target));
            }
            IslandAction::OpenQuickSearch => {
                self.palette_open = true;
                self.palette_query.clear();
                self.palette_selected = 0;
            }
            IslandAction::OpenShellSettings => {
                self.winlogon_status = read_winlogon_shell_status();
                self.shell_settings_open = true;
            }
            IslandAction::MediaPrev
            | IslandAction::MediaPlayPause
            | IslandAction::MediaNext
            | IslandAction::ToggleMute => {
                DynamicIsland::send_media_key(act);
            }
        }
    }

    fn open_batch_rename(&mut self) {
        let pane = self.active_pane;
        let tab = self.panes[pane].active();
        if matches!(tab.location, PaneLocation::Archive { .. } | PaneLocation::ThisPc) {
            self.set_toast("Batch rename works in folders only", GlassPalette::ACCENT_AMBER);
            return;
        }
        let mut targets: Vec<PathBuf> = tab
            .selected
            .iter()
            .filter_map(|&idx| tab.entries.get(idx).map(|e| e.path.clone()))
            .collect();
        if targets.is_empty() {
            if let Some(e) = self.focused_entry(pane) {
                targets.push(e.path);
            }
        }
        if targets.is_empty() {
            self.set_toast("Select one or more items first", GlassPalette::ACCENT_AMBER);
            return;
        }
        self.modal = ModalPrompt::BatchRename(BatchRenameState {
            pane,
            targets,
            find: String::new(),
            replace: String::new(),
            prefix: String::new(),
            suffix: String::new(),
            add_numbering: false,
            start_num: 1,
        });
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let text_focused = ctx.wants_keyboard_input();

        // Collect actions inside closure to keep borrow checker happy
        let mut pending_mode: Option<SuiteMode> = None;
        let mut toggle_quick_look = false;
        let mut open_batch_rename = false;

        ctx.input(|i| {
            let ctrl = i.modifiers.ctrl;
            let alt = i.modifiers.alt;
            let shift = i.modifiers.shift;

            // Global suite mode hotkeys Ctrl+1..5
            if ctrl && i.key_pressed(Key::Num1) {
                pending_mode = Some(SuiteMode::Files);
                return;
            }
            if ctrl && i.key_pressed(Key::Num2) {
                pending_mode = Some(SuiteMode::Tasks);
                return;
            }
            if ctrl && i.key_pressed(Key::Num3) {
                pending_mode = Some(SuiteMode::Cleaner);
                return;
            }
            if ctrl && i.key_pressed(Key::Num4) {
                pending_mode = Some(SuiteMode::Launchpad);
                return;
            }
            if ctrl && i.key_pressed(Key::Num5) {
                pending_mode = Some(SuiteMode::Desktop);
                return;
            }

            if ctrl && i.key_pressed(Key::K) {
                self.palette_open = !self.palette_open;
                if self.palette_open {
                    self.palette_query.clear();
                    self.palette_selected = 0;
                }
                return;
            }
            if i.key_pressed(Key::Escape) {
                if self.palette_open {
                    self.palette_open = false;
                    return;
                }
                if self.quick_look_open {
                    self.quick_look_open = false;
                    return;
                }
                if self.shell_settings_open {
                    self.shell_settings_open = false;
                    return;
                }
                if self.shortcuts_open {
                    self.shortcuts_open = false;
                    return;
                }
                if self.suite_mode == SuiteMode::Launchpad {
                    pending_mode = Some(self.previous_mode);
                    return;
                }
                if !matches!(self.modal, ModalPrompt::None) {
                    self.modal = ModalPrompt::None;
                    return;
                }
                if self.panes[self.active_pane].editing_path {
                    self.panes[self.active_pane].editing_path = false;
                    return;
                }
            }

            if self.palette_open
                || self.shell_settings_open
                || !matches!(self.modal, ModalPrompt::None)
                || text_focused
            {
                return;
            }

            if self.suite_mode != SuiteMode::Files {
                if i.key_pressed(Key::Questionmark) || (shift && i.key_pressed(Key::Slash)) {
                    self.shortcuts_open = !self.shortcuts_open;
                }
                return;
            }

            // Files mode shortcuts + Yazi-style navigation
            if i.key_pressed(Key::Questionmark) || (shift && i.key_pressed(Key::Slash)) {
                self.shortcuts_open = !self.shortcuts_open;
            } else if i.key_pressed(Key::Space) {
                toggle_quick_look = true;
            } else if ctrl && i.key_pressed(Key::R) {
                open_batch_rename = true;
            } else if ctrl && i.key_pressed(Key::Backslash) {
                self.config.dual_pane = !self.config.dual_pane;
            } else if ctrl && i.key_pressed(Key::B) {
                self.sidebar_open = !self.sidebar_open;
            } else if ctrl && i.key_pressed(Key::D) {
                self.config.dock_enabled = !self.config.dock_enabled;
            } else if ctrl && i.key_pressed(Key::L) {
                let pane = &mut self.panes[self.active_pane];
                pane.editing_path = true;
                pane.path_input = match &pane.active().location {
                    PaneLocation::ThisPc => String::new(),
                    PaneLocation::Dir(p) => p.display().to_string(),
                    PaneLocation::Archive { archive_path, .. } => archive_path.display().to_string(),
                };
            } else if ctrl && i.key_pressed(Key::T) {
                let pane = &mut self.panes[self.active_pane];
                let loc = pane.active().location.clone();
                pane.tabs.push(TabState::new(
                    loc,
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                ));
                pane.active_tab = pane.tabs.len() - 1;
            } else if ctrl && i.key_pressed(Key::W) {
                let pane = &mut self.panes[self.active_pane];
                if pane.tabs.len() > 1 {
                    pane.tabs.remove(pane.active_tab);
                    pane.active_tab = pane.active_tab.min(pane.tabs.len() - 1);
                }
            } else if ctrl && i.key_pressed(Key::Tab) {
                let pane = &mut self.panes[self.active_pane];
                if pane.tabs.len() > 1 {
                    pane.active_tab = (pane.active_tab + 1) % pane.tabs.len();
                }
            } else if !ctrl && i.key_pressed(Key::Tab) && self.config.dual_pane {
                self.active_pane = 1 - self.active_pane;
            } else if ctrl && shift && i.key_pressed(Key::N) {
                self.modal = ModalPrompt::NewFolder {
                    pane: self.active_pane,
                    name: "New Folder".to_string(),
                };
            } else if alt && i.key_pressed(Key::Enter) {
                if let Some(idx) = self.panes[self.active_pane].active().focused_idx {
                    if let Some(e) = self.panes[self.active_pane].active().entries.get(idx) {
                        let _ = show_properties_dialog(&e.path);
                    }
                }
            } else if alt && i.key_pressed(Key::ArrowLeft) {
                self.panes[self.active_pane].active_mut().go_back(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            } else if alt && i.key_pressed(Key::ArrowRight) {
                self.panes[self.active_pane].active_mut().go_forward(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            } else if i.key_pressed(Key::Backspace)
                || (alt && i.key_pressed(Key::ArrowUp))
                || (!ctrl && !alt && i.key_pressed(Key::H))
            {
                self.panes[self.active_pane].active_mut().go_up(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            } else if !ctrl && !alt && i.key_pressed(Key::L) {
                self.activate_focused(self.active_pane);
            } else if i.key_pressed(Key::F5) {
                self.panes[self.active_pane].active_mut().load_current(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
                self.refresh_drives();
            } else if i.key_pressed(Key::F2) {
                if let Some(entry) = self.focused_entry(self.active_pane) {
                    self.modal = ModalPrompt::Rename {
                        pane: self.active_pane,
                        target: entry.path,
                        name: entry.name,
                    };
                }
            } else if ctrl && i.key_pressed(Key::C) {
                self.copy_selected(self.active_pane, ClipboardOp::Copy);
            } else if ctrl && i.key_pressed(Key::X) {
                self.copy_selected(self.active_pane, ClipboardOp::Cut);
            } else if ctrl && i.key_pressed(Key::V) {
                self.paste_into(self.active_pane);
            } else if i.key_pressed(Key::Delete) {
                self.delete_selected(self.active_pane, !shift);
            } else if i.key_pressed(Key::ArrowDown) || (!ctrl && i.key_pressed(Key::J)) {
                self.move_selection(self.active_pane, 1);
            } else if i.key_pressed(Key::ArrowUp) || (!ctrl && i.key_pressed(Key::K)) {
                self.move_selection(self.active_pane, -1);
            } else if shift && i.key_pressed(Key::G) {
                self.jump_selection_edge(self.active_pane, false);
            } else if !shift && !ctrl && i.key_pressed(Key::G) {
                if self
                    .pending_g_at
                    .map(|t| t.elapsed() < Duration::from_millis(600))
                    .unwrap_or(false)
                {
                    self.jump_selection_edge(self.active_pane, true);
                    self.pending_g_at = None;
                } else {
                    self.pending_g_at = Some(Instant::now());
                }
            } else if i.key_pressed(Key::Enter) {
                self.activate_focused(self.active_pane);
            }
        });

        if let Some(mode) = pending_mode {
            self.switch_mode(ctx, mode);
        }
        if toggle_quick_look {
            if self.quick_look_open {
                self.quick_look_open = false;
            } else if self.focused_entry(self.active_pane).is_some() {
                self.quick_look_open = true;
            }
        }
        if open_batch_rename {
            self.open_batch_rename();
        }
    }

    fn jump_selection_edge(&mut self, pane_idx: usize, to_top: bool) {
        let tab = self.panes[pane_idx].active_mut();
        if tab.entries.is_empty() {
            return;
        }
        let target = if to_top { 0 } else { tab.entries.len() - 1 };
        tab.focused_idx = Some(target);
        tab.selected.clear();
        tab.selected.insert(target);
        tab.scroll_to_focused = true;
    }

    fn focused_entry(&self, pane_idx: usize) -> Option<FileEntry> {
        let tab = self.panes[pane_idx].active();
        let idx = tab.focused_idx?;
        tab.entries.get(idx).cloned()
    }

    fn move_selection(&mut self, pane_idx: usize, delta: isize) {
        let tab = self.panes[pane_idx].active_mut();
        if tab.entries.is_empty() {
            return;
        }
        let len = tab.entries.len() as isize;
        let cur = tab.focused_idx.unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, len - 1) as usize;
        tab.focused_idx = Some(next);
        tab.selected.clear();
        tab.selected.insert(next);
        tab.scroll_to_focused = true;
    }

    fn activate_focused(&mut self, pane_idx: usize) {
        let Some(entry) = self.focused_entry(pane_idx) else {
            return;
        };

        // Handle virtual Archive browsing navigation
        if let PaneLocation::Archive { archive_path, .. } =
            self.panes[pane_idx].active().location.clone()
        {
            if entry.is_dir() {
                if let Some(idx) = self.panes[pane_idx].active().focused_idx {
                    if let Some(ae) = self.panes[pane_idx].active().archive_view_entries.get(idx) {
                        let next_inner = if ae.path.ends_with('/') {
                            ae.path.clone()
                        } else {
                            format!("{}/", ae.path)
                        };
                        self.panes[pane_idx].active_mut().navigate(
                            PaneLocation::Archive {
                                archive_path,
                                inner_dir: next_inner,
                            },
                            self.config.show_hidden,
                            self.config.sort_by,
                            self.config.sort_order,
                        );
                    }
                }
            } else {
                self.set_toast(
                    "Use 'Extract Archive' to open files inside archive",
                    GlassPalette::ACCENT_INDIGO,
                );
            }
            return;
        }

        if entry.is_dir() {
            self.panes[pane_idx].active_mut().navigate(
                PaneLocation::Dir(entry.path),
                self.config.show_hidden,
                self.config.sort_by,
                self.config.sort_order,
            );
        } else if is_archive_path(&entry.path) {
            self.panes[pane_idx].active_mut().navigate(
                PaneLocation::Archive {
                    archive_path: entry.path,
                    inner_dir: String::new(),
                },
                self.config.show_hidden,
                self.config.sort_by,
                self.config.sort_order,
            );
        } else if let Err(err) = open_item(&entry.path) {
            self.set_toast(err, GlassPalette::ACCENT_ROSE);
        }
    }

    fn start_extract_archive(&mut self, archive_path: PathBuf) {
        let stem = archive_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "extracted".to_string());
        let dest = archive_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(stem);
        self.set_toast(
            format!("Extracting to {}...", dest.display()),
            GlassPalette::ACCENT_INDIGO,
        );
        self.extract_rx = Some(extract_archive_async(archive_path, dest));
    }

    fn copy_selected(&mut self, pane_idx: usize, op: ClipboardOp) {
        let tab = self.panes[pane_idx].active();
        if matches!(tab.location, PaneLocation::Archive { .. }) {
            self.set_toast("Extract archive before copying items", GlassPalette::ACCENT_AMBER);
            return;
        }
        let paths: Vec<PathBuf> = tab
            .selected
            .iter()
            .filter_map(|&idx| tab.entries.get(idx).map(|e| e.path.clone()))
            .collect();
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        self.clipboard.set(op, paths);
        let verb = if op == ClipboardOp::Copy { "Copied" } else { "Cut" };
        self.set_toast(format!("{verb} {count} item(s)"), GlassPalette::ACCENT_CYAN);
    }

    fn paste_into(&mut self, pane_idx: usize) {
        let PaneLocation::Dir(dest) = self.panes[pane_idx].active().location.clone() else {
            return;
        };
        match paste_items(&mut self.clipboard, &dest) {
            Ok(msg) => {
                self.set_toast(msg, GlassPalette::ACCENT_EMERALD);
                self.panes[pane_idx].active_mut().load_current(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            }
            Err(err) => self.set_toast(err, GlassPalette::ACCENT_ROSE),
        }
    }

    fn delete_selected(&mut self, pane_idx: usize, recycle: bool) {
        let tab = self.panes[pane_idx].active();
        if matches!(tab.location, PaneLocation::Archive { .. }) {
            self.set_toast("Cannot delete inside read-only archive", GlassPalette::ACCENT_AMBER);
            return;
        }
        let paths: Vec<PathBuf> = tab
            .selected
            .iter()
            .filter_map(|&idx| tab.entries.get(idx).map(|e| e.path.clone()))
            .collect();
        if paths.is_empty() {
            return;
        }
        match delete_items(&paths, recycle) {
            Ok(msg) => {
                self.set_toast(msg, GlassPalette::ACCENT_AMBER);
                self.panes[pane_idx].active_mut().load_current(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            }
            Err(err) => self.set_toast(err, GlassPalette::ACCENT_ROSE),
        }
    }

    fn execute_palette_cmd(&mut self, ctx: &egui::Context, cmd: PaletteCommand) {
        match cmd {
            PaletteCommand::SwitchMode(m) => self.switch_mode(ctx, m),
            PaletteCommand::ToggleDualPane => self.config.dual_pane = !self.config.dual_pane,
            PaletteCommand::ToggleSidebar => self.sidebar_open = !self.sidebar_open,
            PaletteCommand::ToggleHidden => {
                self.config.show_hidden = !self.config.show_hidden;
                for p in &mut self.panes {
                    p.active_mut().load_current(
                        self.config.show_hidden,
                        self.config.sort_by,
                        self.config.sort_order,
                    );
                }
            }
            PaletteCommand::ToggleDockBar => self.config.dock_enabled = !self.config.dock_enabled,
            PaletteCommand::ToggleStandaloneDock => self.toggle_standalone_dock(ctx),
            PaletteCommand::CycleGlassStyle => self.cycle_glass_style(ctx),
            PaletteCommand::SetViewMode(m) => {
                self.config.view_mode = m;
                self.switch_mode(ctx, SuiteMode::Files);
            }
            PaletteCommand::NewFolder => {
                self.modal = ModalPrompt::NewFolder {
                    pane: self.active_pane,
                    name: "New Folder".to_string(),
                };
            }
            PaletteCommand::BatchRename => self.open_batch_rename(),
            PaletteCommand::QuickLook => {
                if self.focused_entry(self.active_pane).is_some() {
                    self.quick_look_open = true;
                }
            }
            PaletteCommand::OpenTerminal => {
                if let PaneLocation::Dir(p) = &self.panes[self.active_pane].active().location {
                    if let Err(e) = open_terminal(p) {
                        self.set_toast(e, GlassPalette::ACCENT_ROSE);
                    }
                }
            }
            PaletteCommand::OpenShellSettings => {
                self.winlogon_status = read_winlogon_shell_status();
                self.shell_settings_open = true;
            }
            PaletteCommand::RebuildIndex => {
                self.file_index.start_rebuild(default_index_roots(), 60_000, 6);
                self.set_toast("Rebuilding search index...", GlassPalette::ACCENT_CYAN);
            }
            PaletteCommand::GoThisPc => {
                self.switch_mode(ctx, SuiteMode::Files);
                self.panes[self.active_pane].active_mut().navigate(
                    PaneLocation::ThisPc,
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            }
            PaletteCommand::ShowShortcuts => self.shortcuts_open = true,
        }
    }
}

impl eframe::App for GlassExplorerApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.suite_mode == SuiteMode::Desktop || self.shell_dock.standalone_mode {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            [20.0 / 255.0, 20.0 / 255.0, 22.0 / 255.0, 1.0]
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.task_monitor.stop();
        let _ = self.desktop_widgets.save_notes();
        let _ = self.file_index.save_cache_to_disk();
        self.config.last_paths = self
            .panes
            .iter()
            .filter_map(|p| match &p.active().location {
                PaneLocation::Dir(path) => Some(path.clone()),
                _ => None,
            })
            .collect();
        let _ = self.config.save();
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.dwm_dirty {
            apply_win32_dwm_glass(
                frame,
                self.glass_style,
                self.shell_dock.standalone_mode || self.shell_dock.desktop_mode,
            );
            self.dwm_dirty = false;
        }

        let now = Instant::now();
        let dt = now.duration_since(self.last_frame_time).as_secs_f32().min(0.05);
        self.last_frame_time = now;

        self.handle_shortcuts(ctx);

        // Step springs & background pollers
        let mut animating = false;
        self.sidebar_spring
            .set_target(if self.sidebar_open { 1.0 } else { 0.0 });
        animating |= self.sidebar_spring.step(dt);

        self.dual_pane_spring
            .set_target(if self.config.dual_pane { 1.0 } else { 0.0 });
        animating |= self.dual_pane_spring.step(dt);

        self.palette_spring
            .set_target(if self.palette_open { 1.0 } else { 0.0 });
        animating |= self.palette_spring.step(dt);

        for s in &mut self.drive_bar_springs {
            animating |= s.step(dt);
        }
        for pane in &mut self.panes {
            animating |= pane.tab_pill_spring.step(dt);
            animating |= pane.active_mut().poll(dt);
            let focused_path = match &pane.active().location {
                PaneLocation::Archive { .. } => None,
                _ => pane
                    .active()
                    .focused_idx
                    .and_then(|i| pane.active().entries.get(i))
                    .map(|e| e.path.clone()),
            };
            pane.preview.set_target(focused_path.as_deref());
            animating |= pane.preview.poll(ctx, dt);
        }

        // Sync Quick Look preview to active focused item
        if self.quick_look_open {
            let ql_path = match &self.panes[self.active_pane].active().location {
                PaneLocation::Archive { .. } => None,
                _ => self.focused_entry(self.active_pane).map(|e| e.path),
            };
            self.quick_look_preview.set_target(ql_path.as_deref());
            animating |= self.quick_look_preview.poll(ctx, dt);
        }

        animating |= self.shell_dock.step(dt);
        animating |= self.dynamic_island.step(dt);
        animating |= self.desktop_widgets.step(dt);

        // Poll Task Manager snapshot periodically
        if self.last_task_poll.elapsed() >= Duration::from_millis(750) {
            self.last_task_poll = Instant::now();
            self.task_snapshot = self.task_monitor.latest();
            if self.suite_mode == SuiteMode::Tasks {
                animating = true;
            }
        }

        // Poll Disk Cleaner background jobs
        if let Some(updated_targets) = self.cleaner_engine.poll_scan() {
            self.cleaner_targets = updated_targets;
            self.recycle_bin_info = query_recycle_bin();
            self.set_toast("Disk scan complete", GlassPalette::ACCENT_EMERALD);
            animating = true;
        }
        if let Some(report) = self.cleaner_engine.poll_clean() {
            let summary = format!(
                "Cleaned {} ({} files, {} skipped)",
                format_bytes(report.bytes_freed),
                report.files_deleted,
                report.files_skipped
            );
            self.cleaner_last_report = Some(report);
            self.set_toast(summary, GlassPalette::ACCENT_EMERALD);
            self.cleaner_engine.start_scan(self.cleaner_targets.clone());
            animating = true;
        }
        if let Some((root, items)) = self.cleaner_engine.poll_analyze() {
            self.cleaner_large_root = Some(root);
            self.cleaner_large_items = items;
            self.set_toast("Largest items analysis ready", GlassPalette::ACCENT_CYAN);
            animating = true;
        }
        if self.cleaner_engine.is_busy() {
            animating = true;
        }

        // Poll Archive Extraction
        if let Some(rx) = &self.extract_rx {
            if let Ok(res) = rx.try_recv() {
                self.extract_rx = None;
                match res {
                    Ok(dest) => {
                        self.set_toast(
                            format!("Extracted to {}", dest.display()),
                            GlassPalette::ACCENT_EMERALD,
                        );
                        self.panes[self.active_pane].active_mut().load_current(
                            self.config.show_hidden,
                            self.config.sort_by,
                            self.config.sort_order,
                        );
                    }
                    Err(e) => self.set_toast(format!("Extract failed: {e}"), GlassPalette::ACCENT_ROSE),
                }
                animating = true;
            }
        }

        // Poll Ctrl+K directory fallback search
        if let Some((id, results)) = self.search_engine.poll() {
            if self.palette_req_id == Some(id) {
                self.palette_results = results;
                self.palette_selected = 0;
                animating = true;
            }
        }

        if let Some((_, _, t0)) = &self.status_toast {
            if t0.elapsed() > Duration::from_millis(3200) {
                self.status_toast = None;
            } else {
                animating = true;
            }
        }

        // Standalone compact floating dock mode (`--dock`)
        if self.shell_dock.standalone_mode && !self.shell_dock.desktop_mode {
            let active_target = self.suite_mode.to_island();
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let out = self.shell_dock.ui_dock_bar(ui, true, active_target);
                    self.handle_dock_output(ctx, out);
                });
            let start_out = self.shell_dock.ui_start_menu_overlay(ctx);
            self.handle_dock_output(ctx, start_out);
            ctx.request_repaint_after(Duration::from_millis(if animating { 16 } else { 500 }));
            return;
        }

        // Desktop Shell Mode (`--shell` / `Ctrl+5`): Menu Bar + Dynamic Island + Widgets + Dock
        if self.suite_mode == SuiteMode::Desktop {
            egui::TopBottomPanel::top("desktop_menu_bar")
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 4)))
                .show(ctx, |ui| {
                    self.ui_desktop_menu_bar(ui, ctx);
                });

            egui::TopBottomPanel::bottom("desktop_bottom_dock")
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 4)))
                .show(ctx, |ui| {
                    let out = self.shell_dock.ui_dock_bar(ui, true, IslandModeTarget::Desktop);
                    self.handle_dock_output(ctx, out);
                });

            let m = &self.task_snapshot.metrics;
            const GB: f64 = 1024.0 * 1024.0 * 1024.0;
            let telemetry = IslandTelemetry {
                cpu_percent: m.cpu_percent,
                ram_percent: m.ram_percent,
                ram_used_gb: (m.ram_used_bytes as f64 / GB) as f32,
                ram_total_gb: (m.ram_total_bytes as f64 / GB) as f32,
                battery_percent: m.battery_percent,
                battery_charging: m.battery_charging,
                on_ac_power: m.on_ac_power,
                process_count: m.process_count,
                cpu_history: &self.task_snapshot.cpu_history,
                ram_history: &self.task_snapshot.ram_history,
                clock_text: &self.shell_dock.last_clock_str,
                date_text: &self.shell_dock.last_date_str,
                active_mode: self.suite_mode.to_island(),
            };
            let desktop_widgets = &mut self.desktop_widgets;
            let drives = &self.drives;
            let mut widget_out = DesktopWidgetOutput::None;
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 4)))
                .show(ctx, |ui| {
                    draw_frosted_backdrop(
                        ui.painter(),
                        ui.max_rect(),
                        120,
                        GlassPalette::ACCENT_CYAN,
                    );
                    widget_out = desktop_widgets.ui_desktop_surface(ui, &telemetry, drives);
                });
            let island_act = self.dynamic_island.ui(ctx, 4.0, &telemetry);
            self.handle_island_action(ctx, island_act);
            self.handle_widget_output(ctx, widget_out);
        } else {
            // Standard Suite Window (`Files`, `Tasks`, `Cleaner`, `Launchpad`)
            egui::TopBottomPanel::top("top_toolbar")
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6)))
                .show(ctx, |ui| {
                    self.ui_top_toolbar(ui, ctx);
                });

            egui::TopBottomPanel::bottom("bottom_bar")
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 4)))
                .show(ctx, |ui| {
                    if self.config.dock_enabled {
                        let out =
                            self.shell_dock
                                .ui_dock_bar(ui, false, self.suite_mode.to_island());
                        self.handle_dock_output(ctx, out);
                        ui.add_space(2.0);
                    }
                    self.ui_status_bar(ui);
                });

            match self.suite_mode {
                SuiteMode::Files => {
                    let sb_t = self.sidebar_spring.value;
                    if sb_t > 0.02 {
                        egui::SidePanel::left("glass_sidebar")
                            .exact_width(220.0 * sb_t)
                            .resizable(false)
                            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 4)))
                            .show(ctx, |ui| {
                                if sb_t > 0.35 {
                                    self.ui_sidebar(ui);
                                }
                            });
                    }
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 4)))
                        .show(ctx, |ui| {
                            let dual_t = self.dual_pane_spring.value;
                            if dual_t < 0.05 {
                                self.ui_pane(ui, 0, ui.available_rect_before_wrap());
                            } else {
                                let avail = ui.available_rect_before_wrap();
                                let gap = 8.0;
                                let right_w = ((avail.width() - gap) * 0.5 * dual_t).max(1.0);
                                let left_w = (avail.width() - gap - right_w).max(1.0);
                                let left_rect = Rect::from_min_size(
                                    avail.min,
                                    Vec2::new(left_w, avail.height()),
                                );
                                let right_rect = Rect::from_min_size(
                                    Pos2::new(avail.min.x + left_w + gap, avail.min.y),
                                    Vec2::new(right_w, avail.height()),
                                );
                                self.ui_pane(ui, 0, left_rect);
                                if dual_t > 0.2 {
                                    self.ui_pane(ui, 1, right_rect);
                                }
                            }
                        });
                }
                SuiteMode::Tasks => {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6)))
                        .show(ctx, |ui| {
                            self.ui_task_manager(ui);
                        });
                }
                SuiteMode::Cleaner => {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6)))
                        .show(ctx, |ui| {
                            self.ui_disk_cleaner(ui, ctx);
                        });
                }
                SuiteMode::Launchpad => {
                    let mut widget_out = DesktopWidgetOutput::None;
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6)))
                        .show(ctx, |ui| {
                            widget_out = self
                                .desktop_widgets
                                .ui_launchpad_overlay(ui, &self.launchpad_entries);
                        });
                    self.handle_widget_output(ctx, widget_out);
                }
                SuiteMode::Desktop => unreachable!(),
            }

            // Dynamic Island is shown only in Desktop Shell mode so Explorer stays uncluttered like WinRust.
        }

        // Floating overlays shared across modes
        if self.palette_spring.value > 0.02 {
            self.ui_command_palette(ctx);
        }
        if self.quick_look_open {
            self.quick_look_preview
                .ui_quick_look(ctx, &mut self.quick_look_open);
        }
        self.ui_modals(ctx);
        if self.shortcuts_open {
            self.ui_shortcuts_overlay(ctx);
        }
        if self.shell_settings_open {
            self.ui_shell_settings_modal(ctx);
        }
        let start_out = self.shell_dock.ui_start_menu_overlay(ctx);
        self.handle_dock_output(ctx, start_out);

        // Watch active filesystem directory
        if self.suite_mode == SuiteMode::Files {
            let active_dir = match &self.panes[self.active_pane].active().location {
                PaneLocation::Dir(p) => Some(p.clone()),
                _ => None,
            };
            self.watcher.watch(active_dir.as_deref());
            if self.watcher.poll_changed() {
                self.panes[self.active_pane].active_mut().load_current(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            }
        }

        if animating || self.dynamic_island.is_hovered_or_expanded() {
            ctx.request_repaint();
        } else if self.config.dock_enabled || self.suite_mode == SuiteMode::Desktop {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

impl GlassExplorerApp {
    fn handle_dock_output(&mut self, ctx: &egui::Context, out: DockOutput) {
        match out {
            DockOutput::None => {}
            DockOutput::OpenExplorer => self.switch_mode(ctx, SuiteMode::Files),
            DockOutput::SwitchMode(target) => self.switch_mode(ctx, SuiteMode::from_island(target)),
            DockOutput::ToggleDesktopMode => {
                if self.suite_mode == SuiteMode::Desktop {
                    self.switch_mode(ctx, SuiteMode::Files);
                } else {
                    self.switch_mode(ctx, SuiteMode::Desktop);
                }
            }
            DockOutput::OpenQuickSearch => {
                self.palette_open = true;
                self.palette_query.clear();
            }
            DockOutput::OpenShellSettings => {
                self.winlogon_status = read_winlogon_shell_status();
                self.shell_settings_open = true;
            }
            DockOutput::LaunchApp(idx) => {
                self.shell_dock.launch_app(idx);
            }
            DockOutput::OpenPinnedPath(idx) => {
                if let Some((_, path)) = self.shell_dock.pinned_folders.get(idx).cloned() {
                    self.switch_mode(ctx, SuiteMode::Files);
                    self.panes[self.active_pane].active_mut().navigate(
                        PaneLocation::Dir(path),
                        self.config.show_hidden,
                        self.config.sort_by,
                        self.config.sort_order,
                    );
                }
            }
        }
    }

    fn handle_widget_output(&mut self, ctx: &egui::Context, out: DesktopWidgetOutput) {
        match out {
            DesktopWidgetOutput::None => {}
            DesktopWidgetOutput::OpenPath(p) => {
                if p.is_dir() {
                    self.switch_mode(ctx, SuiteMode::Files);
                    self.panes[self.active_pane].active_mut().navigate(
                        PaneLocation::Dir(p),
                        self.config.show_hidden,
                        self.config.sort_by,
                        self.config.sort_order,
                    );
                } else if is_archive_path(&p) {
                    self.switch_mode(ctx, SuiteMode::Files);
                    self.panes[self.active_pane].active_mut().navigate(
                        PaneLocation::Archive {
                            archive_path: p,
                            inner_dir: String::new(),
                        },
                        self.config.show_hidden,
                        self.config.sort_by,
                        self.config.sort_order,
                    );
                } else if let Err(e) = open_item(&p) {
                    self.set_toast(e, GlassPalette::ACCENT_ROSE);
                }
            }
            DesktopWidgetOutput::OpenInExplorer(p) => {
                self.switch_mode(ctx, SuiteMode::Files);
                let target = if p.is_dir() {
                    p
                } else {
                    p.parent().map(Path::to_path_buf).unwrap_or(p)
                };
                self.panes[self.active_pane].active_mut().navigate(
                    PaneLocation::Dir(target),
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            }
            DesktopWidgetOutput::LaunchApp(p) => {
                if let Err(e) = open_item(&p) {
                    self.set_toast(e, GlassPalette::ACCENT_ROSE);
                } else if self.suite_mode == SuiteMode::Launchpad {
                    self.switch_mode(ctx, self.previous_mode);
                }
            }
            DesktopWidgetOutput::OpenTasks => self.switch_mode(ctx, SuiteMode::Tasks),
            DesktopWidgetOutput::OpenCleaner => self.switch_mode(ctx, SuiteMode::Cleaner),
            DesktopWidgetOutput::OpenLaunchpad => self.switch_mode(ctx, SuiteMode::Launchpad),
            DesktopWidgetOutput::CloseLaunchpad => self.switch_mode(ctx, self.previous_mode),
            DesktopWidgetOutput::RefreshDesktopIcons => {
                self.desktop_widgets.refresh_desktop_icons();
                self.set_toast("Desktop icons refreshed", GlassPalette::ACCENT_CYAN);
            }
        }
    }

    fn ui_desktop_menu_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let rect = ui.available_rect_before_wrap();
        let bar_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 32.0));
        draw_liquid_glass_panel(
            ui.painter(),
            bar_rect,
            10,
            Color32::from_rgba_unmultiplied(10, 14, 22, 215),
            GlassPalette::RIM_LIGHT,
            GlassPalette::ACCENT_CYAN,
            0.55,
        );

        ui.allocate_new_ui(
            egui::UiBuilder::new().max_rect(bar_rect.shrink2(Vec2::new(12.0, 2.0))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("Rust-Glass")
                            .strong()
                            .size(12.5)
                            .color(GlassPalette::ACCENT_CYAN),
                    );
                    ui.separator();
                    for (mode, label) in [
                        (SuiteMode::Files, "Files"),
                        (SuiteMode::Tasks, "Tasks"),
                        (SuiteMode::Cleaner, "Cleaner"),
                        (SuiteMode::Launchpad, "Launchpad"),
                        (SuiteMode::Desktop, "Desktop"),
                    ] {
                        if ui
                            .selectable_label(self.suite_mode == mode, RichText::new(label).size(11.5))
                            .clicked()
                        {
                            self.switch_mode(ctx, mode);
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(&self.shell_dock.last_clock_str)
                                .monospace()
                                .strong()
                                .size(11.5)
                                .color(GlassPalette::TEXT_PRIMARY),
                        );
                        ui.separator();
                        if ui.small_button("Exit Shell").clicked() {
                            self.switch_mode(ctx, SuiteMode::Files);
                        }
                        if ui.small_button("Shell Settings").clicked() {
                            self.winlogon_status = read_winlogon_shell_status();
                            self.shell_settings_open = true;
                        }
                        ui.menu_button("Widgets", |ui| {
                            ui.checkbox(&mut self.desktop_widgets.show_clock_widget, "Clock");
                            ui.checkbox(&mut self.desktop_widgets.show_telemetry_widget, "CPU / RAM");
                            ui.checkbox(&mut self.desktop_widgets.show_storage_widget, "Storage");
                            ui.checkbox(&mut self.desktop_widgets.show_notes_widget, "Quick Notes");
                            ui.checkbox(&mut self.desktop_widgets.show_desktop_icons, "Desktop Icons");
                        });
                        if ui
                            .small_button(format!("Material: {}", self.glass_style.label()))
                            .clicked()
                        {
                            self.cycle_glass_style(ctx);
                        }
                        if ui.small_button("Search (Ctrl+K)").clicked() {
                            self.palette_open = true;
                            self.palette_query.clear();
                        }
                    });
                });
            },
        );
        ui.allocate_space(Vec2::new(rect.width(), 32.0));
    }

    fn ui_top_toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let rect = ui.available_rect_before_wrap();
        let bar_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 34.0));
        ui.painter().rect_filled(bar_rect, CornerRadius::ZERO, GlassPalette::BG_CHROME);
        ui.painter().line_segment(
            [Pos2::new(bar_rect.min.x, bar_rect.max.y), Pos2::new(bar_rect.max.x, bar_rect.max.y)],
            egui::Stroke::new(1.0_f32, GlassPalette::DIVIDER),
        );

        ui.allocate_new_ui(
            egui::UiBuilder::new().max_rect(bar_rect.shrink2(Vec2::new(8.0, 2.0))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    // Compact Suite Mode Tabs (Ctrl+1..5)
                    for (mode, icon, label, tip) in [
                        (SuiteMode::Files, Icon::Folder, "Files", "Files Explorer (Ctrl+1)"),
                        (SuiteMode::Tasks, Icon::Tasks, "Tasks", "Task Manager (Ctrl+2)"),
                        (SuiteMode::Cleaner, Icon::Cleaner, "Cleaner", "Disk Cleaner (Ctrl+3)"),
                        (SuiteMode::Launchpad, Icon::Apps, "Apps", "Launchpad (Ctrl+4)"),
                        (SuiteMode::Desktop, Icon::Desktop, "Desktop", "Desktop Shell (Ctrl+5)"),
                    ] {
                        let active = self.suite_mode == mode;
                        let resp = icon_label_button(ui, icon, label, active, 26.0).on_hover_text(tip);
                        if active {
                            ui.painter().line_segment(
                                [Pos2::new(resp.rect.min.x + 6.0, resp.rect.max.y - 1.0), Pos2::new(resp.rect.max.x - 6.0, resp.rect.max.y - 1.0)],
                                egui::Stroke::new(2.0_f32, GlassPalette::ACCENT_BLUE),
                            );
                        }
                        if resp.clicked() {
                            self.switch_mode(ctx, mode);
                        }
                    }

                    ui.add_space(6.0);
                    if self.suite_mode == SuiteMode::Files {
                        if icon_button(ui, Icon::Sidebar, 26.0, self.sidebar_open, "Sidebar (Ctrl+B)").clicked() {
                            self.sidebar_open = !self.sidebar_open;
                        }
                        if icon_button(ui, Icon::ListView, 26.0, self.config.view_mode == ViewMode::List, "Details View").clicked() {
                            self.config.view_mode = ViewMode::List;
                        }
                        if icon_button(ui, Icon::GridView, 26.0, self.config.view_mode == ViewMode::Grid, "Grid View").clicked() {
                            self.config.view_mode = ViewMode::Grid;
                        }
                        if icon_button(ui, Icon::Preview, 26.0, self.config.view_mode == ViewMode::SplitPreview, "Preview Pane").clicked() {
                            self.config.view_mode = if self.config.view_mode == ViewMode::SplitPreview {
                                ViewMode::List
                            } else {
                                ViewMode::SplitPreview
                            };
                        }
                        if icon_button(ui, Icon::DualPane, 26.0, self.config.dual_pane, "Dual Pane (Ctrl+\\)").clicked() {
                            self.config.dual_pane = !self.config.dual_pane;
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        if icon_button(ui, Icon::Info, 26.0, self.shortcuts_open, "Shortcuts (?)").clicked() {
                            self.shortcuts_open = !self.shortcuts_open;
                        }
                        if icon_button(ui, Icon::Settings, 26.0, self.shell_settings_open, "Shell Settings").clicked() {
                            self.winlogon_status = read_winlogon_shell_status();
                            self.shell_settings_open = true;
                        }
                        if icon_label_button(ui, Icon::Search, "Search", false, 26.0)
                            .on_hover_text("Command & File Search (Ctrl+K)")
                            .clicked()
                        {
                            self.palette_open = true;
                            self.palette_query.clear();
                        }
                        if icon_label_button(ui, Icon::Shield, self.glass_style.label(), false, 26.0)
                            .on_hover_text("Switch Theme")
                            .clicked()
                        {
                            self.cycle_glass_style(ctx);
                        }
                        if ui
                            .selectable_label(self.config.dock_enabled, RichText::new("Dock").size(12.0))
                            .on_hover_text("Toggle Taskbar Dock (Ctrl+D)")
                            .clicked()
                        {
                            self.config.dock_enabled = !self.config.dock_enabled;
                        }
                    });
                });
            },
        );
        ui.allocate_space(Vec2::new(rect.width(), 34.0));
    }

    fn ui_task_manager(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_rect_before_wrap();
        draw_liquid_glass_panel(
            ui.painter(),
            avail,
            14,
            GlassPalette::PANEL_DARK,
            GlassPalette::RIM_SUBTLE,
            GlassPalette::ACCENT_ROSE,
            0.7,
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(avail.shrink(14.0)), |ui| {
            let m = self.task_snapshot.metrics.clone();

            // Header telemetry cards
            let card_w = ((ui.available_width() - 20.0) / 3.0).max(180.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                // CPU Card
                let (cpu_rect, _) = ui.allocate_exact_size(Vec2::new(card_w, 108.0), Sense::hover());
                draw_liquid_glass_panel(
                    ui.painter(),
                    cpu_rect,
                    8,
                    GlassPalette::PANEL_CARD,
                    GlassPalette::DIVIDER,
                    GlassPalette::ACCENT_CYAN,
                    0.0,
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(cpu_rect.shrink(10.0)), |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let (g_rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                            draw_ring_gauge(
                                ui.painter(),
                                g_rect.center(),
                                17.0,
                                3.5,
                                (m.cpu_percent / 100.0).clamp(0.0, 1.0),
                                GlassPalette::ACCENT_BLUE,
                                Color32::from_rgb(46, 46, 54),
                            );
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("CPU")
                                        .size(10.5)
                                        .color(GlassPalette::TEXT_MUTED),
                                );
                                ui.label(
                                    RichText::new(format!("{:.1}%", m.cpu_percent))
                                        .strong()
                                        .size(20.0)
                                        .color(GlassPalette::TEXT_PRIMARY),
                                );
                            });
                        });
                        ui.add_space(4.0);
                        let sp_rect = ui.allocate_space(Vec2::new(ui.available_width(), 36.0)).1;
                        draw_sparkline(
                            ui.painter(),
                            sp_rect,
                            &self.task_snapshot.cpu_history,
                            100.0,
                            GlassPalette::ACCENT_BLUE,
                            42,
                            true,
                        );
                    });
                });

                // RAM Card
                let (ram_rect, _) = ui.allocate_exact_size(Vec2::new(card_w, 108.0), Sense::hover());
                draw_liquid_glass_panel(
                    ui.painter(),
                    ram_rect,
                    8,
                    GlassPalette::PANEL_CARD,
                    GlassPalette::DIVIDER,
                    GlassPalette::ACCENT_INDIGO,
                    0.0,
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(ram_rect.shrink(10.0)), |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let (g_rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                            draw_ring_gauge(
                                ui.painter(),
                                g_rect.center(),
                                17.0,
                                3.5,
                                (m.ram_percent / 100.0).clamp(0.0, 1.0),
                                GlassPalette::ACCENT_INDIGO,
                                Color32::from_rgb(46, 46, 54),
                            );
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "MEMORY  ({} / {})",
                                        format_bytes(m.ram_used_bytes),
                                        format_bytes(m.ram_total_bytes)
                                    ))
                                    .size(10.5)
                                    .color(GlassPalette::TEXT_MUTED),
                                );
                                ui.label(
                                    RichText::new(format!("{:.1}%", m.ram_percent))
                                        .strong()
                                        .size(20.0)
                                        .color(GlassPalette::TEXT_PRIMARY),
                                );
                            });
                        });
                        ui.add_space(4.0);
                        let sp_rect = ui.allocate_space(Vec2::new(ui.available_width(), 36.0)).1;
                        draw_sparkline(
                            ui.painter(),
                            sp_rect,
                            &self.task_snapshot.ram_history,
                            100.0,
                            GlassPalette::ACCENT_INDIGO,
                            42,
                            true,
                        );
                    });
                });

                // System & Battery Card
                let (sys_rect, _) = ui.allocate_exact_size(Vec2::new(card_w, 108.0), Sense::hover());
                draw_liquid_glass_panel(
                    ui.painter(),
                    sys_rect,
                    8,
                    GlassPalette::PANEL_CARD,
                    GlassPalette::DIVIDER,
                    GlassPalette::ACCENT_EMERALD,
                    0.0,
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(sys_rect.shrink(12.0)), |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let (b_rect, _) = ui.allocate_exact_size(Vec2::new(26.0, 14.0), Sense::hover());
                            draw_battery_glyph(ui.painter(), b_rect, m.battery_percent, m.battery_charging);
                            let bat_text = match m.battery_percent {
                                Some(p) if m.battery_charging => format!("{p}% Charging"),
                                Some(p) => format!("{p}% Battery"),
                                None => "AC Power".to_string(),
                            };
                            ui.label(
                                RichText::new(bat_text)
                                    .strong()
                                    .color(GlassPalette::ACCENT_EMERALD),
                            );
                        });
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "Processes: {}  •  Threads: {}",
                                m.process_count, m.thread_count
                            ))
                            .size(12.0)
                            .color(GlassPalette::TEXT_PRIMARY),
                        );
                        let hrs = m.uptime_secs / 3600;
                        let mins = (m.uptime_secs % 3600) / 60;
                        ui.label(
                            RichText::new(format!("Uptime: {}h {}m", hrs, mins))
                                .size(11.5)
                                .color(GlassPalette::TEXT_SECONDARY),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Pagefile: {} / {}",
                                format_bytes(m.pagefile_used_bytes),
                                format_bytes(m.pagefile_total_bytes)
                            ))
                            .size(10.5)
                            .color(GlassPalette::TEXT_MUTED),
                        );
                    });
                });
            });

            ui.add_space(10.0);

            // Process controls bar
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.task_filter)
                        .hint_text("Filter processes by name or PID...")
                        .desired_width(280.0),
                );
                let paused = self.task_monitor.is_paused();
                if ui
                    .selectable_label(paused, if paused { "Resume" } else { "Pause" })
                    .clicked()
                {
                    self.task_monitor.set_paused(!paused);
                }
                if ui.button("Refresh").clicked() {
                    self.task_monitor.request_refresh();
                    self.task_snapshot = self.task_monitor.latest();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_kill = self.task_selected_pid.is_some();
                    if ui
                        .add_enabled(
                            can_kill,
                            egui::Button::new(
                                RichText::new("End Task").color(GlassPalette::ACCENT_ROSE),
                            ),
                        )
                        .clicked()
                    {
                        if let Some(pid) = self.task_selected_pid {
                            let name = self
                                .task_snapshot
                                .processes
                                .iter()
                                .find(|p| p.pid == pid)
                                .map(|p| p.name.clone())
                                .unwrap_or_else(|| format!("PID {pid}"));
                            self.modal = ModalPrompt::ConfirmKillProcess { pid, name };
                        }
                    }
                });
            });

            ui.add_space(6.0);

            // Sortable header (clean flat WinRust style with crisp vector sort arrows)
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (col, label, w) in [
                    (ProcessSortBy::Name, "Process Name", 280.0),
                    (ProcessSortBy::Pid, "PID", 80.0),
                    (ProcessSortBy::Cpu, "CPU %", 90.0),
                    (ProcessSortBy::Memory, "Memory", 120.0),
                    (ProcessSortBy::Threads, "Threads", 80.0),
                ] {
                    let active = self.task_sort_by == col;
                    let (cr, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(cr, CornerRadius::same(3), GlassPalette::ROW_HOVER);
                    }
                    let fg = if active { GlassPalette::TEXT_PRIMARY } else { GlassPalette::TEXT_SECONDARY };
                    ui.painter().text(
                        Pos2::new(cr.min.x + 8.0, cr.center().y),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(11.8),
                        fg,
                    );
                    if active {
                        let ic = if self.task_sort_asc { Icon::ChevronUp } else { Icon::ChevronDown };
                        draw_icon(
                            ui.painter(),
                            Rect::from_center_size(Pos2::new(cr.min.x + 26.0 + label.len() as f32 * 6.5, cr.center().y), Vec2::splat(10.0)),
                            ic,
                            GlassPalette::TEXT_PRIMARY,
                        );
                    }
                    if resp.clicked() {
                        if active {
                            self.task_sort_asc = !self.task_sort_asc;
                        } else {
                            self.task_sort_by = col;
                            self.task_sort_asc = col == ProcessSortBy::Name;
                        }
                    }
                }
            });
            ui.separator();

            let mut procs = self.task_snapshot.processes.clone();
            let q = self.task_filter.trim().to_lowercase();
            if !q.is_empty() {
                procs.retain(|p| p.name.to_lowercase().contains(&q) || p.pid.to_string().contains(&q));
            }
            sort_processes(&mut procs, self.task_sort_by, self.task_sort_asc);

            egui::ScrollArea::vertical()
                .id_salt("task_manager_table")
                .auto_shrink([false, false])
                .show_rows(ui, 24.0, procs.len(), |ui, range| {
                    for idx in range {
                        let p = &procs[idx];
                        let is_sel = self.task_selected_pid == Some(p.pid);
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
                        if is_sel {
                            draw_glow_pill(ui.painter(), rect, GlassPalette::ACCENT_CYAN, 0.75);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(6),
                                Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                            );
                        }

                        ui.painter().text(
                            Pos2::new(rect.min.x + 8.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &p.name,
                            egui::FontId::proportional(12.5),
                            GlassPalette::TEXT_PRIMARY,
                        );
                        ui.painter().text(
                            Pos2::new(rect.min.x + 300.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            p.pid.to_string(),
                            egui::FontId::monospace(11.5),
                            GlassPalette::TEXT_MUTED,
                        );
                        ui.painter().text(
                            Pos2::new(rect.min.x + 390.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            format!("{:.1}%", p.cpu_percent),
                            egui::FontId::monospace(11.5),
                            if p.cpu_percent > 20.0 {
                                GlassPalette::ACCENT_AMBER
                            } else {
                                GlassPalette::TEXT_SECONDARY
                            },
                        );
                        ui.painter().text(
                            Pos2::new(rect.min.x + 485.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            format_bytes(p.memory_bytes),
                            egui::FontId::monospace(11.5),
                            GlassPalette::ACCENT_INDIGO,
                        );
                        ui.painter().text(
                            Pos2::new(rect.min.x + 615.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            p.thread_count.to_string(),
                            egui::FontId::monospace(11.5),
                            GlassPalette::TEXT_MUTED,
                        );

                        if resp.clicked() {
                            self.task_selected_pid = Some(p.pid);
                        }
                        if resp.double_clicked() {
                            self.task_selected_pid = Some(p.pid);
                            self.modal = ModalPrompt::ConfirmKillProcess {
                                pid: p.pid,
                                name: p.name.clone(),
                            };
                        }
                    }
                });
        });
    }

    fn ui_disk_cleaner(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let avail = ui.available_rect_before_wrap();
        draw_liquid_glass_panel(
            ui.painter(),
            avail,
            14,
            GlassPalette::PANEL_DARK,
            GlassPalette::RIM_SUBTLE,
            GlassPalette::ACCENT_EMERALD,
            0.7,
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(avail.shrink(14.0)), |ui| {
            let busy = self.cleaner_engine.is_busy();
            let total_selected: u64 = self
                .cleaner_targets
                .iter()
                .filter(|t| t.selected && !t.read_only)
                .map(|t| t.size_bytes)
                .sum();

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Disk Cleaner & Largest Items")
                        .strong()
                        .size(16.0)
                        .color(GlassPalette::TEXT_PRIMARY),
                );
                if busy {
                    ui.spinner();
                    ui.label(
                        RichText::new("Scanning / analyzing...")
                            .size(11.5)
                            .color(GlassPalette::ACCENT_CYAN),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !busy && total_selected > 0,
                            egui::Button::new(
                                RichText::new(format!(
                                    "Clean Selected ({})",
                                    format_bytes(total_selected)
                                ))
                                .color(GlassPalette::ACCENT_ROSE),
                            ),
                        )
                        .clicked()
                    {
                        self.modal = ModalPrompt::ConfirmClean;
                    }
                    if ui
                        .add_enabled(!busy, egui::Button::new("Dry-Run Preview"))
                        .clicked()
                    {
                        self.cleaner_engine
                            .start_clean(self.cleaner_targets.clone(), true);
                    }
                    if ui
                        .add_enabled(!busy, egui::Button::new("Scan Targets"))
                        .clicked()
                    {
                        self.recycle_bin_info = query_recycle_bin();
                        self.cleaner_engine.start_scan(self.cleaner_targets.clone());
                    }
                });
            });

            if let Some(report) = &self.cleaner_last_report {
                ui.label(
                    RichText::new(format!(
                        "Last run: {} reclaimed • {} deleted • {} skipped • {} errors",
                        format_bytes(report.bytes_freed),
                        report.files_deleted,
                        report.files_skipped,
                        report.errors.len()
                    ))
                    .size(11.5)
                    .color(GlassPalette::ACCENT_EMERALD),
                );
            }

            ui.add_space(6.0);

            // Two-column split: Cleanup Targets (left) | Largest Items Analyzer (right)
            let split_avail = ui.available_rect_before_wrap();
            let left_w = (split_avail.width() * 0.50).max(260.0);
            let left_rect = Rect::from_min_size(split_avail.min, Vec2::new(left_w, split_avail.height()));
            let right_rect = Rect::from_min_size(
                Pos2::new(split_avail.min.x + left_w + 12.0, split_avail.min.y),
                Vec2::new((split_avail.width() - left_w - 12.0).max(200.0), split_avail.height()),
            );

            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                ui.label(
                    RichText::new("SAFE CLEANUP TARGETS")
                        .size(10.5)
                        .strong()
                        .color(GlassPalette::TEXT_MUTED),
                );
                ui.add_space(4.0);

                // Recycle Bin quick card
                let (rb_bytes, rb_items) = self.recycle_bin_info;
                let rb_card = ui.available_rect_before_wrap();
                let rb_rect = Rect::from_min_size(rb_card.min, Vec2::new(rb_card.width(), 44.0));
                draw_glass_panel(
                    ui.painter(),
                    rb_rect,
                    10,
                    GlassPalette::PANEL_CARD,
                    GlassPalette::RIM_SUBTLE,
                    true,
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rb_rect.shrink(8.0)), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Recycle Bin: {} ({} items)",
                                format_bytes(rb_bytes),
                                rb_items
                            ))
                            .strong()
                            .color(GlassPalette::ACCENT_AMBER),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled(rb_items > 0, egui::Button::new("Empty Bin"))
                                .clicked()
                            {
                                self.modal = ModalPrompt::ConfirmEmptyRecycleBin;
                            }
                        });
                    });
                });
                ui.allocate_space(Vec2::new(rb_card.width(), 48.0));

                egui::ScrollArea::vertical()
                    .id_salt("cleaner_targets_scroll")
                    .show(ui, |ui| {
                        let max_target_size = self
                            .cleaner_targets
                            .iter()
                            .map(|t| t.size_bytes)
                            .max()
                            .unwrap_or(1)
                            .max(1);
                        for t in &mut self.cleaner_targets {
                            let row_h = 62.0;
                            let (rect, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), row_h),
                                Sense::hover(),
                            );
                            draw_glass_panel(
                                ui.painter(),
                                rect,
                                10,
                                GlassPalette::PANEL_CARD,
                                if t.selected && !t.read_only {
                                    GlassPalette::ACCENT_EMERALD
                                } else {
                                    GlassPalette::RIM_SUBTLE
                                },
                                false,
                            );
                            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink(8.0)), |ui| {
                                ui.horizontal(|ui| {
                                    if t.read_only {
                                        ui.label(
                                            RichText::new("[RO]")
                                                .monospace()
                                                .size(10.5)
                                                .color(GlassPalette::ACCENT_AMBER),
                                        );
                                    } else {
                                        ui.checkbox(&mut t.selected, "");
                                    }
                                    let cat = match t.category {
                                        CleanCategory::TempFiles => "Temp",
                                        CleanCategory::RecycleBin => "Bin",
                                        CleanCategory::WindowsUpdate => "Update",
                                        CleanCategory::BrowserCache => "Browser",
                                        CleanCategory::ThumbCache => "Thumbs",
                                    };
                                    ui.label(RichText::new(&t.name).strong().size(12.5));
                                    ui.label(
                                        RichText::new(cat)
                                            .size(10.0)
                                            .color(GlassPalette::TEXT_MUTED),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} ({} files)",
                                                format_bytes(t.size_bytes),
                                                t.file_count
                                            ))
                                            .monospace()
                                            .size(11.5)
                                            .color(GlassPalette::ACCENT_CYAN),
                                        );
                                    });
                                });
                                let bar_rect = ui.allocate_space(Vec2::new(ui.available_width(), 4.0)).1;
                                let ratio = (t.size_bytes as f64 / max_target_size as f64) as f32;
                                draw_storage_bar(ui.painter(), bar_rect, ratio, ratio);
                                ui.label(
                                    RichText::new(&t.description)
                                        .size(10.5)
                                        .color(GlassPalette::TEXT_SECONDARY),
                                );
                            });
                            ui.add_space(4.0);
                        }
                    });
            });

            let mut reveal_path: Option<PathBuf> = None;
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                ui.label(
                    RichText::new("LARGEST ITEMS ANALYZER")
                        .size(10.5)
                        .strong()
                        .color(GlassPalette::TEXT_MUTED),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.cleaner_analyze_path)
                            .desired_width((ui.available_width() - 90.0).max(120.0)),
                    );
                    if ui
                        .add_enabled(!busy, egui::Button::new("Analyze"))
                        .clicked()
                    {
                        let p = PathBuf::from(self.cleaner_analyze_path.trim());
                        if p.exists() {
                            self.cleaner_engine.start_analyze(p, 25, 5);
                        } else {
                            self.set_toast("Folder does not exist", GlassPalette::ACCENT_ROSE);
                        }
                    }
                });
                if let Some(root) = &self.cleaner_large_root {
                    ui.label(
                        RichText::new(format!("Top items under {}", root.display()))
                            .size(10.5)
                            .color(GlassPalette::TEXT_MUTED),
                    );
                }
                ui.add_space(4.0);
                let max_item = self
                    .cleaner_large_items
                    .first()
                    .map(|i| i.size_bytes)
                    .unwrap_or(1)
                    .max(1);
                egui::ScrollArea::vertical()
                    .id_salt("cleaner_large_scroll")
                    .show(ui, |ui| {
                        for item in &self.cleaner_large_items {
                            ui.horizontal(|ui| {
                                let icon = if item.is_dir { "📁" } else { "📄" };
                                if ui
                                    .link(format!("{icon} {}", item.name))
                                    .on_hover_text(item.path.display().to_string())
                                    .clicked()
                                {
                                    reveal_path = Some(item.path.clone());
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format_bytes(item.size_bytes))
                                            .monospace()
                                            .size(11.0)
                                            .color(GlassPalette::ACCENT_AMBER),
                                    );
                                });
                            });
                            let bar = ui.allocate_space(Vec2::new(ui.available_width(), 4.0)).1;
                            let ratio = (item.size_bytes as f64 / max_item as f64) as f32;
                            draw_storage_bar(ui.painter(), bar, ratio, ratio);
                            ui.add_space(3.0);
                        }
                    });
            });

            if let Some(p) = reveal_path {
                self.switch_mode(ctx, SuiteMode::Files);
                let dir = if p.is_dir() {
                    p
                } else {
                    p.parent().map(Path::to_path_buf).unwrap_or(p)
                };
                self.panes[self.active_pane].active_mut().navigate(
                    PaneLocation::Dir(dir),
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            }
        });
    }

    fn ui_sidebar(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_rect_before_wrap();
        ui.painter().rect_filled(avail, CornerRadius::ZERO, GlassPalette::BG_SIDEBAR);
        ui.painter().line_segment(
            [Pos2::new(avail.max.x, avail.min.y), Pos2::new(avail.max.x, avail.max.y)],
            egui::Stroke::new(1.0_f32, GlassPalette::DIVIDER),
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(avail.shrink2(Vec2::new(10.0, 10.0))), |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.label(
                    RichText::new("QUICK ACCESS")
                        .size(10.5)
                        .strong()
                        .color(GlassPalette::TEXT_MUTED),
                );
                ui.add_space(4.0);

                let draw_nav_row = |ui: &mut egui::Ui, icon: Icon, label: &str, active: bool| -> bool {
                    let row_w = ui.available_width();
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 28.0), Sense::click());
                    if active {
                        ui.painter().rect_filled(rect, CornerRadius::same(5), GlassPalette::ROW_SELECTED);
                        ui.painter().rect_filled(
                            Rect::from_min_max(Pos2::new(rect.min.x + 1.0, rect.min.y + 6.0), Pos2::new(rect.min.x + 3.0, rect.max.y - 6.0)),
                            CornerRadius::same(1),
                            GlassPalette::ACCENT_BLUE,
                        );
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(5), GlassPalette::ROW_HOVER);
                    }
                    let fg = if active { Color32::WHITE } else { GlassPalette::TEXT_SECONDARY };
                    let ic = if active { Color32::from_rgb(96, 165, 250) } else { GlassPalette::TEXT_MUTED };
                    draw_icon(ui.painter(), Rect::from_center_size(Pos2::new(rect.min.x + 14.0, rect.center().y), Vec2::splat(15.0)), icon, ic);
                    ui.painter().text(
                        Pos2::new(rect.min.x + 30.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(12.5),
                        fg,
                    );
                    resp.clicked()
                };

                for (name, path) in quick_access_folders() {
                    let ic = match name {
                        "Home" => Icon::Home,
                        "Desktop" => Icon::Desktop,
                        "Downloads" => Icon::Downloads,
                        "Documents" => Icon::Documents,
                        "Pictures" => Icon::Pictures,
                        "Music" => Icon::Music,
                        "Videos" => Icon::Videos,
                        _ => Icon::Recent,
                    };
                    let active = matches!(
                        &self.panes[self.active_pane].active().location,
                        PaneLocation::Dir(p) if p == &path
                    );
                    if draw_nav_row(ui, ic, name, active) {
                        self.panes[self.active_pane].active_mut().navigate(
                            PaneLocation::Dir(path),
                            self.config.show_hidden,
                            self.config.sort_by,
                            self.config.sort_order,
                        );
                    }
                }

                let is_this_pc = self.panes[self.active_pane].active().location == PaneLocation::ThisPc;
                if draw_nav_row(ui, Icon::ThisPc, "This PC", is_this_pc) {
                    self.panes[self.active_pane].active_mut().navigate(
                        PaneLocation::ThisPc,
                        self.config.show_hidden,
                        self.config.sort_by,
                        self.config.sort_order,
                    );
                }

                ui.add_space(12.0);
                ui.label(
                    RichText::new("DRIVES")
                        .size(10.5)
                        .strong()
                        .color(GlassPalette::TEXT_MUTED),
                );
                ui.add_space(4.0);

                let drives = self.drives.clone();
                for d in drives {
                    let active = matches!(
                        &self.panes[self.active_pane].active().location,
                        PaneLocation::Dir(p) if p == &d.root
                    );
                    let row_w = ui.available_width();
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 46.0), Sense::click());
                    if active {
                        ui.painter().rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(36, 40, 50));
                        ui.painter().rect_filled(
                            Rect::from_min_max(Pos2::new(rect.min.x + 1.0, rect.min.y + 8.0), Pos2::new(rect.min.x + 3.0, rect.max.y - 8.0)),
                            CornerRadius::same(1),
                            GlassPalette::ACCENT_BLUE,
                        );
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(6), GlassPalette::ROW_HOVER);
                    }
                    draw_icon(
                        ui.painter(),
                        Rect::from_center_size(Pos2::new(rect.min.x + 14.0, rect.min.y + 15.0), Vec2::splat(15.0)),
                        Icon::Drive,
                        if active { Color32::from_rgb(96, 165, 250) } else { GlassPalette::TEXT_SECONDARY },
                    );
                    ui.painter().text(
                        Pos2::new(rect.min.x + 29.0, rect.min.y + 14.0),
                        egui::Align2::LEFT_CENTER,
                        d.display_name(),
                        egui::FontId::proportional(12.2),
                        GlassPalette::TEXT_PRIMARY,
                    );
                    let bar_rect = Rect::from_min_size(
                        Pos2::new(rect.min.x + 29.0, rect.min.y + 26.0),
                        Vec2::new((rect.width() - 36.0).max(40.0), 4.0),
                    );
                    draw_storage_bar(ui.painter(), bar_rect, d.used_fraction(), d.used_fraction());
                    let sub = format!("{} free of {}", format_bytes(d.free_bytes), format_bytes(d.total_bytes));
                    ui.painter().text(
                        Pos2::new(rect.min.x + 29.0, rect.min.y + 38.0),
                        egui::Align2::LEFT_CENTER,
                        sub,
                        egui::FontId::proportional(10.0),
                        GlassPalette::TEXT_MUTED,
                    );
                    if resp.clicked() {
                        self.panes[self.active_pane].active_mut().navigate(
                            PaneLocation::Dir(d.root.clone()),
                            self.config.show_hidden,
                            self.config.sort_by,
                            self.config.sort_order,
                        );
                    }
                    ui.add_space(2.0);
                }

                if !self.config.bookmarks.is_empty() {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("PINNED")
                            .size(10.5)
                            .strong()
                            .color(GlassPalette::TEXT_MUTED),
                    );
                    ui.add_space(4.0);
                    let bookmarks = self.config.bookmarks.clone();
                    for bm in bookmarks {
                        let active = matches!(
                            &self.panes[self.active_pane].active().location,
                            PaneLocation::Dir(p) if p == &bm.path
                        );
                        if draw_nav_row(ui, Icon::Bookmark, &bm.name, active) {
                            self.panes[self.active_pane].active_mut().navigate(
                                PaneLocation::Dir(bm.path),
                                self.config.show_hidden,
                                self.config.sort_by,
                                self.config.sort_order,
                            );
                        }
                    }
                }
            });
        });
    }

    fn ui_pane(&mut self, ui: &mut egui::Ui, pane_idx: usize, rect: Rect) {
        let is_active_pane = self.active_pane == pane_idx;
        ui.painter().rect_filled(rect, CornerRadius::ZERO, GlassPalette::BG_BASE);
        if self.config.dual_pane {
            let border = if is_active_pane {
                Color32::from_rgba_unmultiplied(59, 130, 246, 110)
            } else {
                GlassPalette::DIVIDER
            };
            ui.painter().rect_stroke(rect, CornerRadius::same(4), egui::Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
        }

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(6.0, 4.0))), |ui| {
            if ui.rect_contains_pointer(rect) && ui.input(|i| i.pointer.any_pressed()) {
                self.active_pane = pane_idx;
            }

            self.ui_pane_tabs(ui, pane_idx);
            ui.add_space(2.0);
            self.ui_pane_breadcrumbs(ui, pane_idx);
            ui.add_space(4.0);

            let is_this_pc = self.panes[pane_idx].active().location == PaneLocation::ThisPc;
            if is_this_pc {
                self.ui_this_pc(ui, pane_idx);
            } else {
                match self.config.view_mode {
                    ViewMode::List => self.ui_file_list(ui, pane_idx),
                    ViewMode::Grid => self.ui_file_grid(ui, pane_idx),
                    ViewMode::SplitPreview => {
                        let avail = ui.available_rect_before_wrap();
                        let left_w = (avail.width() * 0.62).max(260.0);
                        let left_rect =
                            Rect::from_min_size(avail.min, Vec2::new(left_w, avail.height()));
                        let right_rect = Rect::from_min_size(
                            Pos2::new(avail.min.x + left_w + 6.0, avail.min.y),
                            Vec2::new((avail.width() - left_w - 6.0).max(160.0), avail.height()),
                        );
                        ui.painter().line_segment(
                            [Pos2::new(left_rect.max.x + 3.0, avail.min.y), Pos2::new(left_rect.max.x + 3.0, avail.max.y)],
                            egui::Stroke::new(1.0_f32, GlassPalette::DIVIDER),
                        );
                        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                            self.ui_file_list(ui, pane_idx);
                        });
                        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                            self.panes[pane_idx].preview.ui(ui);
                        });
                    }
                }
            }
        });
    }

    fn ui_pane_tabs(&mut self, ui: &mut egui::Ui, pane_idx: usize) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let tab_count = self.panes[pane_idx].tabs.len();
            let active_tab = self.panes[pane_idx].active_tab;
            let mut switch_to = None;
            let mut close_idx = None;

            for idx in 0..tab_count {
                let title = self.panes[pane_idx].tabs[idx].location.title();
                let is_active = idx == active_tab;
                let w = (title.len() as f32 * 7.2 + 38.0).clamp(90.0, 200.0);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
                if is_active {
                    ui.painter().rect_filled(rect, CornerRadius::same(5), Color32::from_rgb(35, 35, 41));
                    ui.painter().line_segment(
                        [Pos2::new(rect.min.x + 8.0, rect.max.y - 1.5), Pos2::new(rect.max.x - 8.0, rect.max.y - 1.5)],
                        egui::Stroke::new(2.0_f32, GlassPalette::ACCENT_BLUE),
                    );
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(5), GlassPalette::ROW_HOVER);
                }
                let short: String = title.chars().take(18).collect();
                ui.painter().text(
                    Pos2::new(rect.min.x + 10.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    short,
                    egui::FontId::proportional(12.2),
                    if is_active { GlassPalette::TEXT_PRIMARY } else { GlassPalette::TEXT_SECONDARY },
                );
                if tab_count > 1 {
                    let close_r = Rect::from_center_size(Pos2::new(rect.max.x - 13.0, rect.center().y), Vec2::splat(16.0));
                    let c_resp = ui.interact(close_r, ui.id().with(("tab_close", pane_idx, idx)), Sense::click());
                    draw_icon(
                        ui.painter(),
                        close_r.shrink(3.5),
                        Icon::Close,
                        if c_resp.hovered() { Color32::WHITE } else { GlassPalette::TEXT_MUTED },
                    );
                    if c_resp.clicked() {
                        close_idx = Some(idx);
                    }
                }
                if resp.clicked() && close_idx != Some(idx) {
                    switch_to = Some(idx);
                }
            }

            if icon_button(ui, Icon::Plus, 26.0, false, "New Tab (Ctrl+T)").clicked() {
                let loc = self.panes[pane_idx].active().location.clone();
                self.panes[pane_idx].tabs.push(TabState::new(
                    loc,
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                ));
                self.panes[pane_idx].active_tab = self.panes[pane_idx].tabs.len() - 1;
            }

            if let Some(i) = switch_to {
                self.panes[pane_idx].active_tab = i;
            }
            if let Some(i) = close_idx {
                self.panes[pane_idx].tabs.remove(i);
                let len = self.panes[pane_idx].tabs.len();
                self.panes[pane_idx].active_tab = self.panes[pane_idx].active_tab.min(len - 1);
            }
        });
    }

    fn ui_pane_breadcrumbs(&mut self, ui: &mut egui::Ui, pane_idx: usize) {
        let mut extract_archive_target: Option<PathBuf> = None;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let can_back = !self.panes[pane_idx].active().back_stack.is_empty();
            let can_fwd = !self.panes[pane_idx].active().forward_stack.is_empty();
            let has_sel = !self.panes[pane_idx].active().selected.is_empty();

            if ui.add_enabled_ui(can_back, |ui| icon_button(ui, Icon::Back, 28.0, false, "Back (Alt+Left)")).inner.clicked() {
                self.panes[pane_idx].active_mut().go_back(self.config.show_hidden, self.config.sort_by, self.config.sort_order);
            }
            if ui.add_enabled_ui(can_fwd, |ui| icon_button(ui, Icon::Forward, 28.0, false, "Forward (Alt+Right)")).inner.clicked() {
                self.panes[pane_idx].active_mut().go_forward(self.config.show_hidden, self.config.sort_by, self.config.sort_order);
            }
            if icon_button(ui, Icon::Up, 28.0, false, "Up (Backspace)").clicked() {
                self.panes[pane_idx].active_mut().go_up(self.config.show_hidden, self.config.sort_by, self.config.sort_order);
            }
            if icon_button(ui, Icon::Refresh, 28.0, false, "Refresh (F5)").clicked() {
                self.panes[pane_idx].active_mut().load_current(self.config.show_hidden, self.config.sort_by, self.config.sort_order);
            }

            ui.add_space(4.0);
            if icon_label_button(ui, Icon::Plus, "New", false, 28.0).on_hover_text("New Folder (Ctrl+Shift+N)").clicked() {
                self.modal = ModalPrompt::NewFolder { pane: pane_idx, name: "New Folder".to_string() };
            }
            if ui.add_enabled_ui(has_sel, |ui| icon_button(ui, Icon::Cut, 28.0, false, "Cut (Ctrl+X)")).inner.clicked() {
                self.copy_selected(pane_idx, ClipboardOp::Cut);
            }
            if ui.add_enabled_ui(has_sel, |ui| icon_button(ui, Icon::Copy, 28.0, false, "Copy (Ctrl+C)")).inner.clicked() {
                self.copy_selected(pane_idx, ClipboardOp::Copy);
            }
            if ui.add_enabled_ui(!self.clipboard.is_empty(), |ui| icon_button(ui, Icon::Paste, 28.0, false, "Paste (Ctrl+V)")).inner.clicked() {
                self.paste_into(pane_idx);
            }
            if ui.add_enabled_ui(has_sel, |ui| icon_button(ui, Icon::Rename, 28.0, false, "Batch Rename (Ctrl+R)")).inner.clicked() {
                self.open_batch_rename();
            }
            if ui.add_enabled_ui(has_sel, |ui| icon_button(ui, Icon::Trash, 28.0, false, "Delete to Recycle Bin (Del)")).inner.clicked() {
                self.delete_selected(pane_idx, true);
            }
            if icon_button(ui, Icon::Terminal, 28.0, false, "Open Terminal Here").clicked() {
                if let PaneLocation::Dir(p) = &self.panes[pane_idx].active().location {
                    let _ = open_terminal(p);
                }
            }
            if ui.add_enabled_ui(has_sel, |ui| icon_button(ui, Icon::Info, 28.0, false, "Properties (Alt+Enter)")).inner.clicked() {
                if let Some(idx) = self.panes[pane_idx].active().focused_idx {
                    if let Some(e) = self.panes[pane_idx].active().entries.get(idx) {
                        let _ = show_properties_dialog(&e.path);
                    }
                }
            }

            ui.add_space(6.0);
            // Crisp Address / Breadcrumb Bar (WinRust style)
            let addr_w = ui.available_width().max(120.0);
            let (addr_rect, _) = ui.allocate_exact_size(Vec2::new(addr_w, 28.0), Sense::hover());
            ui.painter().rect_filled(addr_rect, CornerRadius::same(5), Color32::from_rgb(30, 30, 35));
            ui.painter().rect_stroke(addr_rect, CornerRadius::same(5), egui::Stroke::new(1.0_f32, GlassPalette::DIVIDER), egui::StrokeKind::Inside);

            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(addr_rect.shrink2(Vec2::new(6.0, 2.0))), |ui| {
                ui.horizontal_centered(|ui| {
                    if self.panes[pane_idx].editing_path {
                        let resp = ui.add(
                            TextEdit::singleline(&mut self.panes[pane_idx].path_input)
                                .frame(false)
                                .desired_width(ui.available_width()),
                        );
                        resp.request_focus();
                        if ui.input(|i| i.key_pressed(Key::Enter)) {
                            let raw = self.panes[pane_idx].path_input.trim().to_string();
                            let p = PathBuf::from(&raw);
                            self.panes[pane_idx].editing_path = false;
                            if p.is_dir() {
                                self.panes[pane_idx].active_mut().navigate(PaneLocation::Dir(p), self.config.show_hidden, self.config.sort_by, self.config.sort_order);
                            } else if is_archive_path(&p) && p.exists() {
                                self.panes[pane_idx].active_mut().navigate(PaneLocation::Archive { archive_path: p, inner_dir: String::new() }, self.config.show_hidden, self.config.sort_by, self.config.sort_order);
                            } else {
                                self.set_toast("Path does not exist", GlassPalette::ACCENT_ROSE);
                            }
                        }
                    } else {
                        draw_icon(ui.painter(), Rect::from_center_size(Pos2::new(ui.cursor().min.x + 8.0, addr_rect.center().y), Vec2::splat(13.0)), Icon::Folder, GlassPalette::TEXT_MUTED);
                        ui.add_space(18.0);
                        let loc = self.panes[pane_idx].active().location.clone();
                        match loc {
                            PaneLocation::ThisPc => {
                                ui.label(RichText::new("This PC").size(12.2).color(GlassPalette::TEXT_PRIMARY));
                            }
                            PaneLocation::Dir(path) => {
                                let mut accum = PathBuf::new();
                                let mut first = true;
                                for comp in path.components() {
                                    accum.push(comp.as_os_str());
                                    let label = comp.as_os_str().to_string_lossy().to_string();
                                    if label == "\\" {
                                        continue;
                                    }
                                    if !first {
                                        let r = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover()).0;
                                        draw_icon(ui.painter(), r, Icon::ChevronRight, GlassPalette::TEXT_MUTED);
                                    }
                                    first = false;
                                    let target = accum.clone();
                                    if ui.add(egui::Button::new(RichText::new(label).size(12.2).color(GlassPalette::TEXT_PRIMARY)).frame(false)).clicked() {
                                        self.panes[pane_idx].active_mut().navigate(PaneLocation::Dir(target), self.config.show_hidden, self.config.sort_by, self.config.sort_order);
                                    }
                                }
                            }
                            PaneLocation::Archive { archive_path, inner_dir } => {
                                let arch_name = archive_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Archive".to_string());
                                if ui.add(egui::Button::new(RichText::new(arch_name).size(12.2).color(GlassPalette::ACCENT_INDIGO)).frame(false)).clicked() {
                                    self.panes[pane_idx].active_mut().navigate(PaneLocation::Archive { archive_path: archive_path.clone(), inner_dir: String::new() }, self.config.show_hidden, self.config.sort_by, self.config.sort_order);
                                }
                                let mut accum = String::new();
                                for seg in inner_dir.split('/').filter(|s| !s.is_empty()) {
                                    accum.push_str(seg);
                                    accum.push('/');
                                    let target = accum.clone();
                                    let r = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover()).0;
                                    draw_icon(ui.painter(), r, Icon::ChevronRight, GlassPalette::TEXT_MUTED);
                                    if ui.add(egui::Button::new(RichText::new(seg).size(12.2)).frame(false)).clicked() {
                                        self.panes[pane_idx].active_mut().navigate(PaneLocation::Archive { archive_path: archive_path.clone(), inner_dir: target }, self.config.show_hidden, self.config.sort_by, self.config.sort_order);
                                    }
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button(RichText::new("Extract").color(GlassPalette::ACCENT_EMERALD)).clicked() {
                                        extract_archive_target = Some(archive_path.clone());
                                    }
                                });
                            }
                        }
                        if !matches!(self.panes[pane_idx].active().location, PaneLocation::Archive { .. }) {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, Icon::Rename, 22.0, false, "Edit Path (Ctrl+L)").clicked() {
                                    self.panes[pane_idx].editing_path = true;
                                    self.panes[pane_idx].path_input = match &self.panes[pane_idx].active().location {
                                        PaneLocation::ThisPc => String::new(),
                                        PaneLocation::Dir(p) => p.display().to_string(),
                                        PaneLocation::Archive { archive_path, .. } => archive_path.display().to_string(),
                                    };
                                }
                            });
                        }
                    }
                });
            });
        });

        if let Some(arch) = extract_archive_target {
            self.start_extract_archive(arch);
        }
    }

    fn ui_this_pc(&mut self, ui: &mut egui::Ui, pane_idx: usize) {
        ui.add_space(6.0);
        ui.label(
            RichText::new("Devices and Drives")
                .size(15.0)
                .strong()
                .color(GlassPalette::TEXT_PRIMARY),
        );
        ui.add_space(8.0);

        let drives = self.drives.clone();
        let mut navigate_to = None;

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (idx, d) in drives.iter().enumerate() {
                    let card_size = Vec2::new(260.0, 96.0);
                    let (rect, resp) = ui.allocate_exact_size(card_size, Sense::click());
                    let hovered = resp.hovered();
                    draw_liquid_glass_panel(
                        ui.painter(),
                        rect,
                        12,
                        if hovered {
                            Color32::from_rgba_unmultiplied(32, 42, 62, 210)
                        } else {
                            GlassPalette::PANEL_CARD
                        },
                        if hovered {
                            GlassPalette::ACCENT_CYAN
                        } else {
                            GlassPalette::RIM_SUBTLE
                        },
                        GlassPalette::ACCENT_CYAN,
                        if hovered { 0.85 } else { 0.35 },
                    );

                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink(12.0)), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("🖴")
                                    .size(24.0)
                                    .color(GlassPalette::ACCENT_CYAN),
                            );
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(d.display_name())
                                        .strong()
                                        .size(13.5)
                                        .color(GlassPalette::TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} free of {}",
                                        format_bytes(d.free_bytes),
                                        format_bytes(d.total_bytes)
                                    ))
                                    .size(11.0)
                                    .color(GlassPalette::TEXT_SECONDARY),
                                );
                            });
                        });
                        ui.add_space(8.0);
                        let bar_rect = ui.allocate_space(Vec2::new(ui.available_width(), 8.0)).1;
                        let anim = self
                            .drive_bar_springs
                            .get(idx)
                            .map(|s| s.value)
                            .unwrap_or_else(|| d.used_fraction());
                        draw_storage_bar(ui.painter(), bar_rect, d.used_fraction(), anim);
                    });

                    if resp.clicked() {
                        navigate_to = Some(d.root.clone());
                    }
                }
            });
        });

        if let Some(root) = navigate_to {
            self.panes[pane_idx].active_mut().navigate(
                PaneLocation::Dir(root),
                self.config.show_hidden,
                self.config.sort_by,
                self.config.sort_order,
            );
        }
    }

    fn ui_file_list(&mut self, ui: &mut egui::Ui, pane_idx: usize) {
        let in_archive = matches!(
            self.panes[pane_idx].active().location,
            PaneLocation::Archive { .. }
        );

        let full_w = ui.available_width();
        let size_col_w = 82.0_f32;
        let type_col_w = 96.0_f32;
        let date_col_w = 132.0_f32;
        let show_date = full_w > 520.0;
        let show_type = full_w > 400.0;

        let (hdr_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, 26.0), Sense::hover());
        ui.painter().line_segment(
            [Pos2::new(hdr_rect.min.x, hdr_rect.max.y), Pos2::new(hdr_rect.max.x, hdr_rect.max.y)],
            egui::Stroke::new(1.0_f32, GlassPalette::DIVIDER),
        );

        let size_x0 = hdr_rect.max.x - size_col_w;
        let type_x0 = size_x0 - if show_type { type_col_w } else { 0.0 };
        let date_x0 = type_x0 - if show_date { date_col_w } else { 0.0 };

        let mut click_sort: Option<SortBy> = None;
        let draw_col_hdr = |ui: &mut egui::Ui, x0: f32, x1: f32, label: &str, col: SortBy| {
            let cr = Rect::from_min_max(Pos2::new(x0, hdr_rect.min.y), Pos2::new(x1, hdr_rect.max.y));
            let resp = ui.interact(cr, ui.id().with(("col_hdr", pane_idx, label)), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(cr, CornerRadius::same(3), GlassPalette::ROW_HOVER);
            }
            let active = self.config.sort_by == col;
            let fg = if active { GlassPalette::TEXT_PRIMARY } else { GlassPalette::TEXT_SECONDARY };
            ui.painter().text(
                Pos2::new(x0 + 8.0, cr.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(11.8),
                fg,
            );
            if active {
                let icon = if self.config.sort_order == SortOrder::Ascending {
                    Icon::ChevronUp
                } else {
                    Icon::ChevronDown
                };
                draw_icon(
                    ui.painter(),
                    Rect::from_center_size(Pos2::new(x0 + 8.0 + label.len() as f32 * 6.8 + 10.0, cr.center().y), Vec2::splat(10.0)),
                    icon,
                    GlassPalette::TEXT_PRIMARY,
                );
            }
            if x0 > hdr_rect.min.x + 1.0 {
                ui.painter().line_segment(
                    [Pos2::new(x0, hdr_rect.min.y + 5.0), Pos2::new(x0, hdr_rect.max.y - 5.0)],
                    egui::Stroke::new(1.0_f32, GlassPalette::DIVIDER),
                );
            }
            if resp.clicked() {
                return Some(col);
            }
            None
        };

        if let Some(c) = draw_col_hdr(ui, hdr_rect.min.x, date_x0, "Name", SortBy::Name) { click_sort = Some(c); }
        if show_date {
            if let Some(c) = draw_col_hdr(ui, date_x0, type_x0, "Date modified", SortBy::Modified) { click_sort = Some(c); }
        }
        if show_type {
            if let Some(c) = draw_col_hdr(ui, type_x0, size_x0, "Type", SortBy::Extension) { click_sort = Some(c); }
        }
        if let Some(c) = draw_col_hdr(ui, size_x0, hdr_rect.max.x, "Size", SortBy::Size) { click_sort = Some(c); }

        if let Some(col) = click_sort {
            if self.config.sort_by == col {
                self.config.sort_order = match self.config.sort_order {
                    SortOrder::Ascending => SortOrder::Descending,
                    SortOrder::Descending => SortOrder::Ascending,
                };
            } else {
                self.config.sort_by = col;
                self.config.sort_order = SortOrder::Ascending;
            }
            sort_entries(&mut self.panes[pane_idx].active_mut().entries, self.config.sort_by, self.config.sort_order);
        }

        if let Some(err) = &self.panes[pane_idx].active().error {
            ui.add_space(6.0);
            ui.label(RichText::new(err).color(GlassPalette::ACCENT_ROSE));
            return;
        }

        let entries = self.panes[pane_idx].active().entries.clone();
        let archive_entries = self.panes[pane_idx].active().archive_view_entries.clone();
        let focused = self.panes[pane_idx].active().focused_idx;
        let selected = self.panes[pane_idx].active().selected.clone();
        let scroll_to = self.panes[pane_idx].active().scroll_to_focused;
        self.panes[pane_idx].active_mut().scroll_to_focused = false;

        let mut click_action: Option<(usize, bool, bool)> = None;
        let mut double_click: Option<usize> = None;
        let mut ctx_action: Option<ContextAction> = None;

        egui::ScrollArea::vertical()
            .id_salt(("file_list", pane_idx))
            .auto_shrink([false, false])
            .show_rows(ui, 27.0, entries.len(), |ui, row_range| {
                for idx in row_range {
                    let e = &entries[idx];
                    let row_w = ui.available_width();
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 27.0), Sense::click());

                    let is_sel = selected.contains(&idx);
                    let is_foc = focused == Some(idx);
                    if is_foc && scroll_to {
                        resp.scroll_to_me(Some(Align::Center));
                    }

                    if is_sel || is_foc {
                        draw_glow_pill(ui.painter(), rect, GlassPalette::ACCENT_BLUE, if is_sel { 1.0 } else { 0.65 });
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(4), GlassPalette::ROW_HOVER);
                    }

                    if !in_archive {
                        if let Some(tex) = self.icon_cache.get_icon(ui.ctx(), &e.path, e.is_dir()) {
                            let icon_rect = Rect::from_center_size(Pos2::new(rect.min.x + 17.0, rect.center().y), Vec2::splat(16.0));
                            ui.painter().image(tex.id(), icon_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                        } else {
                            let ic = if e.is_dir() { Icon::Folder } else if is_archive_path(&e.path) { Icon::Archive } else { Icon::File };
                            draw_icon(ui.painter(), Rect::from_center_size(Pos2::new(rect.min.x + 17.0, rect.center().y), Vec2::splat(15.0)), ic, entry_color(e));
                        }
                    } else {
                        let ic = if e.is_dir() { Icon::Folder } else { Icon::Archive };
                        draw_icon(ui.painter(), Rect::from_center_size(Pos2::new(rect.min.x + 17.0, rect.center().y), Vec2::splat(15.0)), ic, entry_color(e));
                    }

                    let name_clip = ui.painter().with_clip_rect(Rect::from_min_max(Pos2::new(rect.min.x + 30.0, rect.min.y), Pos2::new(date_x0 - 6.0, rect.max.y)));
                    name_clip.text(
                        Pos2::new(rect.min.x + 32.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &e.name,
                        egui::FontId::proportional(12.6),
                        if is_sel || is_foc { Color32::WHITE } else { GlassPalette::TEXT_PRIMARY },
                    );

                    if show_date {
                        ui.painter().text(
                            Pos2::new(date_x0 + 8.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &e.modified_str,
                            egui::FontId::proportional(11.6),
                            GlassPalette::TEXT_SECONDARY,
                        );
                    }

                    if show_type {
                        let kind_label = if in_archive {
                            archive_entries
                                .get(idx)
                                .map(|ae| if ae.is_dir { "File folder".to_string() } else { compression_method_label(ae.method).to_string() })
                                .unwrap_or_default()
                        } else if e.is_dir() {
                            "File folder".to_string()
                        } else if e.extension.is_empty() {
                            "File".to_string()
                        } else {
                            format!("{} file", e.extension.to_uppercase())
                        };
                        ui.painter().text(
                            Pos2::new(type_x0 + 8.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            kind_label,
                            egui::FontId::proportional(11.6),
                            GlassPalette::TEXT_SECONDARY,
                        );
                    }

                    let size_text = if in_archive {
                        archive_entries
                            .get(idx)
                            .map(|ae| if ae.is_dir { String::new() } else { format_bytes(ae.uncompressed_size) })
                            .unwrap_or_else(|| e.format_size())
                    } else if e.is_dir() {
                        String::new()
                    } else {
                        e.format_size()
                    };
                    ui.painter().text(
                        Pos2::new(rect.max.x - 10.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        size_text,
                        egui::FontId::proportional(11.6),
                        GlassPalette::TEXT_SECONDARY,
                    );

                    if resp.clicked() {
                        let mods = ui.input(|i| i.modifiers);
                        click_action = Some((idx, mods.ctrl, mods.shift));
                    }
                    if resp.double_clicked() {
                        double_click = Some(idx);
                    }
                    if !in_archive {
                        resp.context_menu(|ui| {
                            ctx_action = self.ui_entry_context_menu(ui, pane_idx, e);
                        });
                    }
                }
            });

        self.apply_list_interactions(pane_idx, click_action, double_click, ctx_action);
    }

    fn ui_file_grid(&mut self, ui: &mut egui::Ui, pane_idx: usize) {
        let entries = self.panes[pane_idx].active().entries.clone();
        let selected = self.panes[pane_idx].active().selected.clone();
        let in_archive = matches!(
            self.panes[pane_idx].active().location,
            PaneLocation::Archive { .. }
        );
        let mut click_action: Option<(usize, bool, bool)> = None;
        let mut double_click: Option<usize> = None;
        let mut ctx_action: Option<ContextAction> = None;

        egui::ScrollArea::vertical()
            .id_salt(("file_grid", pane_idx))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (idx, e) in entries.iter().enumerate() {
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(118.0, 96.0), Sense::click());
                        let is_sel = selected.contains(&idx);
                        if is_sel {
                            draw_glow_pill(ui.painter(), rect, GlassPalette::ACCENT_CYAN, 0.9);
                        } else if resp.hovered() {
                            draw_glass_panel(
                                ui.painter(),
                                rect,
                                10,
                                Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                                GlassPalette::RIM_SUBTLE,
                                false,
                            );
                        } else {
                            draw_glass_panel(
                                ui.painter(),
                                rect,
                                10,
                                GlassPalette::PANEL_CARD,
                                Color32::TRANSPARENT,
                                false,
                            );
                        }

                        if !in_archive {
                            if let Some(tex) = self.icon_cache.get_icon_large(ui.ctx(), &e.path, e.is_dir()) {
                                let ir = Rect::from_center_size(Pos2::new(rect.center().x, rect.min.y + 34.0), Vec2::splat(34.0));
                                ui.painter().image(tex.id(), ir, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                            } else {
                                let ic = if e.is_dir() { Icon::Folder } else if is_archive_path(&e.path) { Icon::Archive } else { Icon::File };
                                draw_icon(ui.painter(), Rect::from_center_size(Pos2::new(rect.center().x, rect.min.y + 34.0), Vec2::splat(28.0)), ic, entry_color(e));
                            }
                        } else {
                            let ic = if e.is_dir() { Icon::Folder } else { Icon::Archive };
                            draw_icon(ui.painter(), Rect::from_center_size(Pos2::new(rect.center().x, rect.min.y + 34.0), Vec2::splat(28.0)), ic, entry_color(e));
                        }

                        let short_name: String = if e.name.chars().count() > 15 {
                            format!("{}…", e.name.chars().take(14).collect::<String>())
                        } else {
                            e.name.clone()
                        };
                        ui.painter().text(
                            Pos2::new(rect.center().x, rect.max.y - 26.0),
                            egui::Align2::CENTER_CENTER,
                            short_name,
                            egui::FontId::proportional(11.5),
                            GlassPalette::TEXT_PRIMARY,
                        );
                        ui.painter().text(
                            Pos2::new(rect.center().x, rect.max.y - 11.0),
                            egui::Align2::CENTER_CENTER,
                            e.format_size(),
                            egui::FontId::monospace(10.0),
                            GlassPalette::TEXT_MUTED,
                        );

                        if resp.clicked() {
                            let mods = ui.input(|i| i.modifiers);
                            click_action = Some((idx, mods.ctrl, mods.shift));
                        }
                        if resp.double_clicked() {
                            double_click = Some(idx);
                        }
                        if !in_archive {
                            resp.context_menu(|ui| {
                                ctx_action = self.ui_entry_context_menu(ui, pane_idx, e);
                            });
                        }
                    }
                });
            });

        self.apply_list_interactions(pane_idx, click_action, double_click, ctx_action);
    }

    fn apply_list_interactions(
        &mut self,
        pane_idx: usize,
        click_action: Option<(usize, bool, bool)>,
        double_click: Option<usize>,
        ctx_action: Option<ContextAction>,
    ) {
        if let Some((idx, ctrl, _shift)) = click_action {
            let tab = self.panes[pane_idx].active_mut();
            if ctrl {
                if !tab.selected.remove(&idx) {
                    tab.selected.insert(idx);
                }
            } else {
                tab.selected.clear();
                tab.selected.insert(idx);
            }
            tab.focused_idx = Some(idx);
        }
        if let Some(idx) = double_click {
            self.panes[pane_idx].active_mut().focused_idx = Some(idx);
            self.activate_focused(pane_idx);
        }
        if let Some(act) = ctx_action {
            self.handle_context_action(pane_idx, act);
        }
    }

    fn ui_entry_context_menu(
        &self,
        ui: &mut egui::Ui,
        _pane_idx: usize,
        entry: &FileEntry,
    ) -> Option<ContextAction> {
        let mut action = None;
        if ui.button("Open").clicked() {
            action = Some(ContextAction::Open(entry.path.clone(), entry.is_dir()));
            ui.close_menu();
        }
        if !entry.is_dir() && is_archive_path(&entry.path) {
            if ui.button("Browse Archive Inline").clicked() {
                action = Some(ContextAction::BrowseArchive(entry.path.clone()));
                ui.close_menu();
            }
            if ui.button("Extract Archive Here").clicked() {
                action = Some(ContextAction::ExtractArchive(entry.path.clone()));
                ui.close_menu();
            }
        }
        if ui.button("Quick Look (Space)").clicked() {
            action = Some(ContextAction::QuickLook);
            ui.close_menu();
        }
        if entry.is_dir() && ui.button("Open in New Tab").clicked() {
            action = Some(ContextAction::OpenInNewTab(entry.path.clone()));
            ui.close_menu();
        }
        if !entry.is_dir() && ui.button("Open With...").clicked() {
            action = Some(ContextAction::OpenWith(entry.path.clone()));
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Cut (Ctrl+X)").clicked() {
            action = Some(ContextAction::Cut);
            ui.close_menu();
        }
        if ui.button("Copy (Ctrl+C)").clicked() {
            action = Some(ContextAction::Copy);
            ui.close_menu();
        }
        if !self.clipboard.is_empty() && ui.button("Paste (Ctrl+V)").clicked() {
            action = Some(ContextAction::Paste);
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Rename (F2)").clicked() {
            action = Some(ContextAction::Rename(entry.path.clone(), entry.name.clone()));
            ui.close_menu();
        }
        if ui.button("Batch Rename (Ctrl+R)").clicked() {
            action = Some(ContextAction::BatchRename);
            ui.close_menu();
        }
        if ui.button("Delete (Recycle Bin)").clicked() {
            action = Some(ContextAction::Delete(true));
            ui.close_menu();
        }
        if ui.button("Copy Path").clicked() {
            action = Some(ContextAction::CopyPath(entry.path.clone()));
            ui.close_menu();
        }
        ui.separator();
        if ui.button("New Folder").clicked() {
            action = Some(ContextAction::NewFolder);
            ui.close_menu();
        }
        if ui.button("Open Terminal Here").clicked() {
            action = Some(ContextAction::OpenTerminal(entry.path.clone()));
            ui.close_menu();
        }
        if ui.button("Reveal in Windows Explorer").clicked() {
            action = Some(ContextAction::Reveal(entry.path.clone()));
            ui.close_menu();
        }
        if entry.is_dir() && ui.button("Pin to Bookmarks").clicked() {
            action = Some(ContextAction::PinBookmark(entry.name.clone(), entry.path.clone()));
            ui.close_menu();
        }
        if ui.button("Properties (Alt+Enter)").clicked() {
            action = Some(ContextAction::Properties(entry.path.clone()));
            ui.close_menu();
        }
        action
    }

    fn handle_context_action(&mut self, pane_idx: usize, act: ContextAction) {
        match act {
            ContextAction::Open(p, is_dir) => {
                if is_dir {
                    self.panes[pane_idx].active_mut().navigate(
                        PaneLocation::Dir(p),
                        self.config.show_hidden,
                        self.config.sort_by,
                        self.config.sort_order,
                    );
                } else if is_archive_path(&p) {
                    self.panes[pane_idx].active_mut().navigate(
                        PaneLocation::Archive {
                            archive_path: p,
                            inner_dir: String::new(),
                        },
                        self.config.show_hidden,
                        self.config.sort_by,
                        self.config.sort_order,
                    );
                } else if let Err(e) = open_item(&p) {
                    self.set_toast(e, GlassPalette::ACCENT_ROSE);
                }
            }
            ContextAction::BrowseArchive(p) => {
                self.panes[pane_idx].active_mut().navigate(
                    PaneLocation::Archive {
                        archive_path: p,
                        inner_dir: String::new(),
                    },
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            }
            ContextAction::ExtractArchive(p) => self.start_extract_archive(p),
            ContextAction::QuickLook => self.quick_look_open = true,
            ContextAction::OpenInNewTab(p) => {
                let pane = &mut self.panes[pane_idx];
                pane.tabs.push(TabState::new(
                    PaneLocation::Dir(p),
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                ));
                pane.active_tab = pane.tabs.len() - 1;
            }
            ContextAction::OpenWith(p) => {
                let _ = open_with_dialog(&p);
            }
            ContextAction::Cut => self.copy_selected(pane_idx, ClipboardOp::Cut),
            ContextAction::Copy => self.copy_selected(pane_idx, ClipboardOp::Copy),
            ContextAction::Paste => self.paste_into(pane_idx),
            ContextAction::Rename(target, name) => {
                self.modal = ModalPrompt::Rename {
                    pane: pane_idx,
                    target,
                    name,
                };
            }
            ContextAction::BatchRename => self.open_batch_rename(),
            ContextAction::Delete(recycle) => self.delete_selected(pane_idx, recycle),
            ContextAction::CopyPath(p) => match copy_path_to_clipboard(&p) {
                Ok(m) => self.set_toast(m, GlassPalette::ACCENT_CYAN),
                Err(e) => self.set_toast(e, GlassPalette::ACCENT_ROSE),
            },
            ContextAction::NewFolder => {
                self.modal = ModalPrompt::NewFolder {
                    pane: pane_idx,
                    name: "New Folder".to_string(),
                };
            }
            ContextAction::OpenTerminal(p) => {
                if let Err(e) = open_terminal(&p) {
                    self.set_toast(e, GlassPalette::ACCENT_ROSE);
                }
            }
            ContextAction::Reveal(p) => {
                let _ = open_in_system_explorer(&p);
            }
            ContextAction::PinBookmark(name, path) => {
                self.config.add_bookmark(name.clone(), path.clone());
                self.shell_dock.pinned_folders.push((name, path));
                self.set_toast("Pinned to Bookmarks", GlassPalette::ACCENT_EMERALD);
            }
            ContextAction::Properties(p) => {
                if let Err(e) = show_properties_dialog(&p) {
                    self.set_toast(e, GlassPalette::ACCENT_ROSE);
                }
            }
        }
    }

    fn ui_status_bar(&self, ui: &mut egui::Ui) {
        let tab = self.panes[self.active_pane].active();
        let idx_stats = self.file_index.stats();
        ui.horizontal(|ui| {
            match self.suite_mode {
                SuiteMode::Files => {
                    ui.label(
                        RichText::new(format!(
                            "{} folders  •  {} files  •  {}  •  {} ms",
                            tab.total_dirs,
                            tab.total_files,
                            format_bytes(tab.total_size),
                            tab.elapsed_ms
                        ))
                        .size(11.0)
                        .color(GlassPalette::TEXT_SECONDARY),
                    );
                    if !tab.selected.is_empty() {
                        ui.label(
                            RichText::new(format!("  |  {} selected", tab.selected.len()))
                                .size(11.0)
                                .color(GlassPalette::ACCENT_CYAN),
                        );
                    }
                }
                SuiteMode::Tasks => {
                    let m = &self.task_snapshot.metrics;
                    ui.label(
                        RichText::new(format!(
                            "CPU {:.1}%  •  RAM {:.1}%  •  {} processes",
                            m.cpu_percent, m.ram_percent, m.process_count
                        ))
                        .size(11.0)
                        .color(GlassPalette::TEXT_SECONDARY),
                    );
                }
                SuiteMode::Cleaner => {
                    ui.label(
                        RichText::new(format!(
                            "{} cleanup targets  •  Recycle Bin {}",
                            self.cleaner_targets.len(),
                            format_bytes(self.recycle_bin_info.0)
                        ))
                        .size(11.0)
                        .color(GlassPalette::TEXT_SECONDARY),
                    );
                }
                SuiteMode::Launchpad => {
                    ui.label(
                        RichText::new(format!("{} installed apps indexed", self.launchpad_entries.len()))
                            .size(11.0)
                            .color(GlassPalette::TEXT_SECONDARY),
                    );
                }
                SuiteMode::Desktop => {}
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let idx_label = if idx_stats.indexing {
                    "Indexing...".to_string()
                } else {
                    format!("{} indexed", idx_stats.total_entries)
                };
                ui.label(
                    RichText::new(idx_label)
                        .size(10.5)
                        .color(GlassPalette::TEXT_MUTED),
                );
                if let Some((msg, col, _)) = &self.status_toast {
                    ui.label(RichText::new(msg).size(11.5).color(*col));
                    ui.separator();
                }
            });
        });
    }

    fn ui_command_palette(&mut self, ctx: &egui::Context) {
        let t = self.palette_spring.value;
        let screen = ctx.screen_rect();
        let width = (screen.width() * 0.58).clamp(380.0, 680.0);
        let height = 430.0 * t;
        let rect = Rect::from_center_size(
            Pos2::new(screen.center().x, screen.min.y + 84.0 + height * 0.5),
            Vec2::new(width, height),
        );

        egui::Area::new(egui::Id::new("cmd_palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                ui.set_min_size(rect.size());
                ui.set_max_size(rect.size());
                draw_liquid_glass_panel(
                    ui.painter(),
                    rect,
                    16,
                    Color32::from_rgba_unmultiplied(12, 16, 26, 244),
                    GlassPalette::ACCENT_CYAN,
                    GlassPalette::ACCENT_CYAN,
                    1.0,
                );

                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink(14.0)), |ui| {
                    let idx_stats = self.file_index.stats();
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            TextEdit::singleline(&mut self.palette_query)
                                .hint_text("Search commands, indexed files (e.g. *.rs), or math...")
                                .desired_width((ui.available_width() - 120.0).max(200.0)),
                        );
                        resp.request_focus();
                        if ui
                            .small_button(if idx_stats.indexing {
                                "Indexing..."
                            } else {
                                "Rebuild Index"
                            })
                            .clicked()
                        {
                            self.file_index.start_rebuild(default_index_roots(), 60_000, 6);
                        }
                    });

                    // Instant indexed search + fallback BFS query
                    if self.palette_query != self.palette_last_searched {
                        self.palette_last_searched = self.palette_query.clone();
                        let q = self.palette_query.trim();
                        if q.len() >= 2 {
                            self.palette_index_results = self.file_index.query(q, 24);
                            let root = match &self.panes[self.active_pane].active().location {
                                PaneLocation::Dir(p) => p.clone(),
                                _ => PathBuf::from("C:\\"),
                            };
                            self.palette_req_id =
                                Some(self.search_engine.search(root, q.to_string(), 16, 4));
                        } else {
                            self.palette_index_results.clear();
                            self.palette_results.clear();
                        }
                    }

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);

                    let q = self.palette_query.trim();
                    let cmds: Vec<_> = PaletteCommand::all()
                        .into_iter()
                        .filter_map(|(name, desc, cmd)| {
                            fuzzy_score(q, name).map(|(score, _)| (score, name, desc, cmd))
                        })
                        .collect();

                    let mut exec_cmd: Option<PaletteCommand> = None;
                    let mut open_search_path: Option<(PathBuf, bool)> = None;

                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (_score, name, desc, cmd) in cmds.iter().take(7) {
                            if ui
                                .selectable_label(
                                    false,
                                    RichText::new(format!("⚡ {}  —  {}", name, desc))
                                        .size(12.5)
                                        .color(GlassPalette::TEXT_PRIMARY),
                                )
                                .clicked()
                            {
                                exec_cmd = Some(cmd.clone());
                            }
                        }

                        if !self.palette_index_results.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!(
                                    "INSTANT INDEX ({} indexed)",
                                    idx_stats.total_entries
                                ))
                                .size(10.0)
                                .color(GlassPalette::ACCENT_EMERALD),
                            );
                            for res in &self.palette_index_results {
                                let icon = if res.is_dir { "📁" } else { "📄" };
                                if ui
                                    .selectable_label(
                                        false,
                                        format!("{} {}  ({})", icon, res.name, res.parent_display),
                                    )
                                    .clicked()
                                {
                                    open_search_path = Some((res.path.clone(), res.is_dir));
                                }
                            }
                        } else if !self.palette_results.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("FILES & FOLDERS")
                                    .size(10.0)
                                    .color(GlassPalette::TEXT_MUTED),
                            );
                            for res in &self.palette_results {
                                let icon = if res.is_dir { "📁" } else { "📄" };
                                if ui
                                    .selectable_label(
                                        false,
                                        format!("{} {}  ({})", icon, res.name, res.parent_display),
                                    )
                                    .clicked()
                                {
                                    open_search_path = Some((res.path.clone(), res.is_dir));
                                }
                            }
                        }
                    });

                    if let Some(cmd) = exec_cmd {
                        self.palette_open = false;
                        self.execute_palette_cmd(ctx, cmd);
                    }
                    if let Some((path, is_dir)) = open_search_path {
                        self.palette_open = false;
                        self.switch_mode(ctx, SuiteMode::Files);
                        if is_dir {
                            self.panes[self.active_pane].active_mut().navigate(
                                PaneLocation::Dir(path),
                                self.config.show_hidden,
                                self.config.sort_by,
                                self.config.sort_order,
                            );
                        } else if let Some(parent) = path.parent() {
                            self.panes[self.active_pane].active_mut().navigate(
                                PaneLocation::Dir(parent.to_path_buf()),
                                self.config.show_hidden,
                                self.config.sort_by,
                                self.config.sort_order,
                            );
                        }
                    }
                });
            });
    }

    fn ui_modals(&mut self, ctx: &egui::Context) {
        let mut submit = false;
        let mut cancel = false;

        match &mut self.modal {
            ModalPrompt::None => return,
            ModalPrompt::NewFolder { name, .. } => {
                egui::Window::new("New Folder")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        let r = ui.text_edit_singleline(name);
                        r.request_focus();
                        ui.horizontal(|ui| {
                            if ui.button("Create").clicked()
                                || ui.input(|i| i.key_pressed(Key::Enter))
                            {
                                submit = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            ModalPrompt::NewFile { name, .. } => {
                egui::Window::new("New File")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        let r = ui.text_edit_singleline(name);
                        r.request_focus();
                        ui.horizontal(|ui| {
                            if ui.button("Create").clicked()
                                || ui.input(|i| i.key_pressed(Key::Enter))
                            {
                                submit = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            ModalPrompt::Rename { name, .. } => {
                egui::Window::new("Rename Item")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        let r = ui.text_edit_singleline(name);
                        r.request_focus();
                        ui.horizontal(|ui| {
                            if ui.button("Rename").clicked()
                                || ui.input(|i| i.key_pressed(Key::Enter))
                            {
                                submit = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            ModalPrompt::BatchRename(state) => {
                egui::Window::new(format!("Batch Rename ({} items)", state.targets.len()))
                    .collapsible(false)
                    .resizable(true)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .default_size(Vec2::new(520.0, 380.0))
                    .show(ctx, |ui| {
                        egui::Grid::new("batch_rename_grid")
                            .num_columns(2)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                ui.label("Find:");
                                ui.text_edit_singleline(&mut state.find);
                                ui.end_row();
                                ui.label("Replace:");
                                ui.text_edit_singleline(&mut state.replace);
                                ui.end_row();
                                ui.label("Prefix:");
                                ui.text_edit_singleline(&mut state.prefix);
                                ui.end_row();
                                ui.label("Suffix:");
                                ui.text_edit_singleline(&mut state.suffix);
                                ui.end_row();
                                ui.checkbox(&mut state.add_numbering, "Append numbering");
                                ui.add(
                                    egui::DragValue::new(&mut state.start_num)
                                        .prefix("Start: ")
                                        .range(0..=9999),
                                );
                                ui.end_row();
                            });

                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("LIVE PREVIEW")
                                .size(10.0)
                                .strong()
                                .color(GlassPalette::TEXT_MUTED),
                        );
                        egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                            for (i, t) in state.targets.iter().enumerate() {
                                let orig = t
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_default();
                                let next = state.compute_new_name(&orig, i);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&orig)
                                            .monospace()
                                            .size(11.0)
                                            .color(GlassPalette::TEXT_SECONDARY),
                                    );
                                    ui.label("→");
                                    ui.label(
                                        RichText::new(next)
                                            .monospace()
                                            .size(11.0)
                                            .color(GlassPalette::ACCENT_EMERALD),
                                    );
                                });
                            }
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("Apply Rename").clicked() {
                                submit = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            ModalPrompt::ConfirmKillProcess { pid, name } => {
                egui::Window::new("End Task Confirmation")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.label(format!(
                            "Terminate process \"{name}\" (PID {pid})? Unsaved data may be lost."
                        ));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .button(RichText::new("End Task").color(GlassPalette::ACCENT_ROSE))
                                .clicked()
                            {
                                submit = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            ModalPrompt::ConfirmClean => {
                egui::Window::new("Confirm Disk Cleanup")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.label("Permanently remove files from all checked non-read-only targets?");
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .button(RichText::new("Clean Now").color(GlassPalette::ACCENT_ROSE))
                                .clicked()
                            {
                                submit = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            ModalPrompt::ConfirmEmptyRecycleBin => {
                egui::Window::new("Confirm Empty Recycle Bin")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.label(format!(
                            "Permanently delete {} ({} items) in Recycle Bin?",
                            format_bytes(self.recycle_bin_info.0),
                            self.recycle_bin_info.1
                        ));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .button(RichText::new("Empty Bin").color(GlassPalette::ACCENT_ROSE))
                                .clicked()
                            {
                                submit = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
        }

        if cancel {
            self.modal = ModalPrompt::None;
            return;
        }
        if submit {
            let modal = std::mem::replace(&mut self.modal, ModalPrompt::None);
            match modal {
                ModalPrompt::NewFolder { pane, name } => {
                    if let PaneLocation::Dir(dir) = &self.panes[pane].active().location {
                        match create_folder(dir, name.trim()) {
                            Ok(_) => {
                                self.set_toast("Folder created", GlassPalette::ACCENT_EMERALD);
                                self.panes[pane].active_mut().load_current(
                                    self.config.show_hidden,
                                    self.config.sort_by,
                                    self.config.sort_order,
                                );
                            }
                            Err(e) => self.set_toast(e, GlassPalette::ACCENT_ROSE),
                        }
                    }
                }
                ModalPrompt::NewFile { pane, name } => {
                    if let PaneLocation::Dir(dir) = &self.panes[pane].active().location {
                        match create_file(dir, name.trim()) {
                            Ok(_) => {
                                self.set_toast("File created", GlassPalette::ACCENT_EMERALD);
                                self.panes[pane].active_mut().load_current(
                                    self.config.show_hidden,
                                    self.config.sort_by,
                                    self.config.sort_order,
                                );
                            }
                            Err(e) => self.set_toast(e, GlassPalette::ACCENT_ROSE),
                        }
                    }
                }
                ModalPrompt::Rename { pane, target, name } => {
                    match rename_item(&target, name.trim()) {
                        Ok(_) => {
                            self.set_toast("Renamed", GlassPalette::ACCENT_EMERALD);
                            self.panes[pane].active_mut().load_current(
                                self.config.show_hidden,
                                self.config.sort_by,
                                self.config.sort_order,
                            );
                        }
                        Err(e) => self.set_toast(e, GlassPalette::ACCENT_ROSE),
                    }
                }
                ModalPrompt::BatchRename(state) => {
                    let mut ok_count = 0usize;
                    let mut err_count = 0usize;
                    for (i, target) in state.targets.iter().enumerate() {
                        let orig = target
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        let new_name = state.compute_new_name(&orig, i);
                        if !new_name.is_empty() && new_name != orig {
                            match rename_item(target, &new_name) {
                                Ok(_) => ok_count += 1,
                                Err(_) => err_count += 1,
                            }
                        }
                    }
                    self.set_toast(
                        format!("Batch renamed {ok_count} item(s), {err_count} skipped"),
                        if err_count == 0 {
                            GlassPalette::ACCENT_EMERALD
                        } else {
                            GlassPalette::ACCENT_AMBER
                        },
                    );
                    self.panes[state.pane].active_mut().load_current(
                        self.config.show_hidden,
                        self.config.sort_by,
                        self.config.sort_order,
                    );
                }
                ModalPrompt::ConfirmKillProcess { pid, name } => match kill_process(pid) {
                    Ok(()) => {
                        self.set_toast(format!("Ended {name} ({pid})"), GlassPalette::ACCENT_AMBER);
                        self.task_selected_pid = None;
                        self.task_monitor.request_refresh();
                    }
                    Err(e) => self.set_toast(format!("End Task failed: {e}"), GlassPalette::ACCENT_ROSE),
                },
                ModalPrompt::ConfirmClean => {
                    self.cleaner_engine
                        .start_clean(self.cleaner_targets.clone(), false);
                }
                ModalPrompt::ConfirmEmptyRecycleBin => match empty_recycle_bin(false) {
                    Ok(()) => {
                        self.set_toast("Recycle Bin emptied", GlassPalette::ACCENT_EMERALD);
                        self.recycle_bin_info = query_recycle_bin();
                        self.cleaner_engine.start_scan(self.cleaner_targets.clone());
                    }
                    Err(e) => self.set_toast(format!("Empty Bin failed: {e}"), GlassPalette::ACCENT_ROSE),
                },
                ModalPrompt::None => {}
            }
        }
    }

    fn ui_shell_settings_modal(&mut self, ctx: &egui::Context) {
        let mut close = false;
        egui::Window::new("Shell Settings & Safe Winlogon Guide")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(560.0, 440.0))
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                draw_liquid_glass_panel(
                    ui.painter(),
                    rect,
                    16,
                    Color32::from_rgba_unmultiplied(12, 16, 26, 246),
                    GlassPalette::RIM_LIGHT,
                    GlassPalette::ACCENT_CYAN,
                    1.0,
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink(16.0)), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Shell Replacement Settings")
                                .strong()
                                .size(15.0)
                                .color(GlassPalette::ACCENT_CYAN),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Close").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Zero automatic registry edits: Rust-Glass Suite never modifies Winlogon, IFEO, \
                             or system services on startup. Inspect your current state below:",
                        )
                        .size(11.5)
                        .color(GlassPalette::TEXT_SECONDARY),
                    );
                    ui.add_space(8.0);

                    let st = &self.winlogon_status;
                    draw_glass_panel(
                        ui.painter(),
                        ui.available_rect_before_wrap()
                            .with_max_y(ui.cursor().top() + 86.0),
                        10,
                        GlassPalette::PANEL_CARD,
                        GlassPalette::RIM_SUBTLE,
                        false,
                    );
                    ui.indent("winlogon_info", |ui| {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "Effective Shell: {}",
                                st.effective_shell()
                            ))
                            .strong()
                            .color(if st.is_custom_shell() {
                                GlassPalette::ACCENT_AMBER
                            } else {
                                GlassPalette::ACCENT_EMERALD
                            }),
                        );
                        ui.label(
                            RichText::new(format!(
                                "HKCU Shell: {}",
                                st.hkcu_shell.as_deref().unwrap_or("<unset — uses HKLM>")
                            ))
                            .monospace()
                            .size(11.0),
                        );
                        ui.label(
                            RichText::new(format!(
                                "HKLM Shell: {}",
                                st.hklm_shell.as_deref().unwrap_or("explorer.exe")
                            ))
                            .monospace()
                            .size(11.0),
                        );
                        ui.label(
                            RichText::new(format!("Binary: {}", st.current_exe.display()))
                                .monospace()
                                .size(10.5)
                                .color(GlassPalette::TEXT_MUTED),
                        );
                    });

                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("SAFE OPT-IN WINLOGON SWITCHING")
                            .size(10.5)
                            .strong()
                            .color(GlassPalette::ACCENT_AMBER),
                    );
                    ui.label(
                        RichText::new(
                            "1. Try Desktop Mode safely on top of Explorer first (`--shell` or Ctrl+5).\n\
                             2. When ready, run `scripts\\enable-rust-shell.ps1` (backs up your existing HKCU \
                                Winlogon Shell value and prompts before applying).\n\
                             3. To revert at any time, run `scripts\\restore-windows-explorer.ps1`.",
                        )
                        .size(11.5)
                        .color(GlassPalette::TEXT_PRIMARY),
                    );

                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("EMERGENCY RECOVERY RUNBOOK")
                            .size(10.5)
                            .strong()
                            .color(GlassPalette::ACCENT_ROSE),
                    );
                    ui.label(
                        RichText::new(
                            "If a custom shell fails to start: press Ctrl+Alt+Del -> Task Manager -> \
                             Run new task -> type `explorer.exe` -> Enter.",
                        )
                        .size(11.5)
                        .color(GlassPalette::TEXT_SECONDARY),
                    );

                    ui.add_space(10.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.desktop_widgets.show_clock_widget, "Clock");
                        ui.checkbox(&mut self.desktop_widgets.show_telemetry_widget, "Telemetry");
                        ui.checkbox(&mut self.desktop_widgets.show_storage_widget, "Storage");
                        ui.checkbox(&mut self.desktop_widgets.show_notes_widget, "Notes");
                        ui.checkbox(&mut self.desktop_widgets.show_desktop_icons, "Icons");
                    });
                });
            });

        if close {
            self.shell_settings_open = false;
        }
    }

    fn ui_shortcuts_overlay(&mut self, ctx: &egui::Context) {
        egui::Window::new("Keyboard Shortcuts")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                for (k, desc) in [
                    ("Ctrl + 1 / 2 / 3 / 4 / 5", "Files / Tasks / Cleaner / Launchpad / Desktop"),
                    ("Ctrl + K", "Command Palette & Instant Indexed Search"),
                    ("Space", "Quick Look modal preview (images/code/archives)"),
                    ("Ctrl + R", "Batch Rename with live preview"),
                    ("j / k / h / l / gg / G", "Yazi-style navigation (Down/Up/Parent/Open/Top/Bottom)"),
                    ("Ctrl + T / W / Tab", "New / Close / Cycle Tabs"),
                    ("Ctrl + \\ / Tab", "Toggle Dual Pane / Switch Active Pane"),
                    ("Ctrl + B / Ctrl + D", "Toggle Sidebar / Toggle Bottom Dock"),
                    ("Ctrl + L", "Edit Path / Breadcrumb"),
                    ("Ctrl + Shift + N", "New Folder"),
                    ("Ctrl + C / X / V", "Copy / Cut / Paste"),
                    ("F2 / Del / Shift+Del", "Rename / Recycle / Permanent Delete"),
                    ("Alt+Left / Right / Backspace", "Back / Forward / Up"),
                    ("?", "Toggle this Shortcuts Overlay"),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{:<26}", k))
                                .monospace()
                                .strong()
                                .color(GlassPalette::ACCENT_CYAN),
                        );
                        ui.label(desc);
                    });
                }
                ui.add_space(6.0);
                if ui.button("Close").clicked() {
                    self.shortcuts_open = false;
                }
            });
    }
}

enum ContextAction {
    Open(PathBuf, bool),
    BrowseArchive(PathBuf),
    ExtractArchive(PathBuf),
    QuickLook,
    OpenInNewTab(PathBuf),
    OpenWith(PathBuf),
    Cut,
    Copy,
    Paste,
    Rename(PathBuf, String),
    BatchRename,
    Delete(bool),
    CopyPath(PathBuf),
    NewFolder,
    OpenTerminal(PathBuf),
    Reveal(PathBuf),
    PinBookmark(String, PathBuf),
    Properties(PathBuf),
}

fn entry_glyph(e: &FileEntry) -> &'static str {
    if e.is_dir() {
        "📁"
    } else {
        match e.extension.as_str() {
            "rs" | "py" | "js" | "ts" | "c" | "cpp" | "h" | "toml" | "json" => "⌘",
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" => "🖼",
            "mp3" | "wav" | "flac" | "ogg" => "🎵",
            "mp4" | "mkv" | "webm" | "avi" => "🎬",
            "zip" | "apk" | "jar" | "docx" | "xlsx" | "whl" | "7z" | "rar" | "tar" | "gz" => "📦",
            "exe" | "msi" | "bat" | "ps1" => "⚙",
            _ => "📄",
        }
    }
}

fn entry_color(e: &FileEntry) -> Color32 {
    if e.is_dir() {
        GlassPalette::ACCENT_CYAN
    } else {
        match e.extension.as_str() {
            "rs" | "toml" | "json" => GlassPalette::ACCENT_AMBER,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => GlassPalette::ACCENT_EMERALD,
            "exe" | "msi" | "bat" | "ps1" => GlassPalette::ACCENT_ROSE,
            "zip" | "apk" | "jar" | "docx" | "xlsx" | "whl" | "7z" | "rar" => {
                GlassPalette::ACCENT_INDIGO
            }
            _ => GlassPalette::TEXT_SECONDARY,
        }
    }
}
