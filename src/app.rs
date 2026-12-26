//! Main Rust-Glass Windows Explorer & Standalone Glass Shell/Dock application.

use std::collections::HashSet;
use std::path::PathBuf;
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
use crate::config::{AppConfig, GlassPreset, SortBy, SortOrder, ViewMode};
use crate::fs_engine::{
    enumerate_drives, format_bytes, sort_entries, DirLoader, DriveInfo, FileEntry,
};
use crate::fs_watcher::DirWatcher;
use crate::glass_theme::{
    apply_egui_glass_style, apply_win32_dwm_glass, draw_glass_panel, draw_glow_pill,
    draw_storage_bar, GlassPalette, GlassStyle,
};
use crate::preview::PreviewPane;
use crate::search::{fuzzy_score, SearchEngine, SearchResult};
use crate::shell_dock::{DockOutput, ShellDock};
use crate::win_icons::WinIconCache;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneLocation {
    ThisPc,
    Dir(PathBuf),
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
        }
    }
}

pub struct TabState {
    pub location: PaneLocation,
    pub back_stack: Vec<PaneLocation>,
    pub forward_stack: Vec<PaneLocation>,
    pub entries: Vec<FileEntry>,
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
    pub fn new(location: PaneLocation, show_hidden: bool, sort_by: SortBy, sort_order: SortOrder) -> Self {
        let mut tab = Self {
            location: location.clone(),
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            entries: Vec::new(),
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
        match &self.location {
            PaneLocation::ThisPc => {}
            PaneLocation::Dir(p) => {
                if let Some(parent) = p.parent() {
                    let next = PaneLocation::Dir(parent.to_path_buf());
                    self.navigate(next, show_hidden, sort_by, sort_order);
                } else {
                    self.navigate(PaneLocation::ThisPc, show_hidden, sort_by, sort_order);
                }
            }
        }
    }

    pub fn load_current(&mut self, show_hidden: bool, sort_by: SortBy, sort_order: SortOrder) {
        self.selected.clear();
        self.focused_idx = None;
        self.selection_spring.initialized = false;
        self.error = None;
        match &self.location {
            PaneLocation::ThisPc => {
                self.entries.clear();
                self.loading = false;
                self.pending_req_id = None;
                self.stagger_elapsed = 0.0;
            }
            PaneLocation::Dir(path) => {
                let id = self.loader.request_load(path.clone(), show_hidden, sort_by, sort_order);
                self.pending_req_id = Some(id);
                self.loading = true;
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
    ToggleDualPane,
    ToggleSidebar,
    ToggleHidden,
    ToggleDockBar,
    ToggleStandaloneDock,
    ToggleDesktopMode,
    CycleGlassStyle,
    SetViewMode(ViewMode),
    NewFolder,
    OpenTerminal,
    GoThisPc,
    ShowShortcuts,
}

impl PaletteCommand {
    fn all() -> Vec<(&'static str, &'static str, PaletteCommand)> {
        vec![
            ("View: List Mode", "Switch active pane to List view", PaletteCommand::SetViewMode(ViewMode::List)),
            ("View: Grid Mode", "Switch active pane to Grid tiles", PaletteCommand::SetViewMode(ViewMode::Grid)),
            ("View: Split Preview", "Show live text/code/image preview pane", PaletteCommand::SetViewMode(ViewMode::SplitPreview)),
            ("Layout: Toggle Dual Pane", "Ctrl+\\ — Side-by-side dual explorer panes", PaletteCommand::ToggleDualPane),
            ("Layout: Toggle Sidebar", "Ctrl+B — Collapse or expand navigation drawer", PaletteCommand::ToggleSidebar),
            ("Dock: Toggle Glass Dock Strip", "Show or hide bottom pinned dock", PaletteCommand::ToggleDockBar),
            ("Shell: Standalone Glass Dock", "Morph window into floating Glass Shell Dock", PaletteCommand::ToggleStandaloneDock),
            ("Shell: Desktop Mode", "Toggle full-screen Glass Desktop overlay", PaletteCommand::ToggleDesktopMode),
            ("Theme: Cycle Glass Material", "Obsidian Acrylic / Mica Dark / Tabbed Mica / Frosted", PaletteCommand::CycleGlassStyle),
            ("File: New Folder", "Ctrl+Shift+N — Create directory here", PaletteCommand::NewFolder),
            ("File: Toggle Hidden Items", "Show or hide hidden/system files", PaletteCommand::ToggleHidden),
            ("Go: This PC & Drives", "View mounted drives and storage bars", PaletteCommand::GoThisPc),
            ("Tools: Open Terminal Here", "Launch Windows Terminal / PowerShell", PaletteCommand::OpenTerminal),
            ("Help: Keyboard Shortcuts", "? — View all keyboard shortcuts", PaletteCommand::ShowShortcuts),
        ]
    }
}

#[derive(Debug, Clone)]
enum ModalPrompt {
    None,
    NewFolder { pane: usize, name: String },
    NewFile { pane: usize, name: String },
    Rename { pane: usize, target: PathBuf, name: String },
}

pub struct GlassExplorerApp {
    pub config: AppConfig,
    pub glass_style: GlassStyle,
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

    // Ctrl+K Command + Fuzzy File Search Palette
    pub palette_query: String,
    pub palette_last_searched: String,
    pub palette_results: Vec<SearchResult>,
    pub palette_selected: usize,
    pub palette_req_id: Option<u64>,
    pub search_engine: SearchEngine,

    // Shell Dock
    pub shell_dock: ShellDock,
    pub icon_cache: WinIconCache,
    pub watcher: DirWatcher,
    pub dwm_dirty: bool,
    pub last_frame_time: Instant,

    // Modals & status toast
    modal: ModalPrompt,
    status_toast: Option<(String, Color32, Instant)>,
}

impl GlassExplorerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let config = AppConfig::load();
        let glass_style = match config.glass_preset {
            GlassPreset::Obsidian => GlassStyle::ObsidianAcrylic,
            GlassPreset::Acrylic => GlassStyle::ObsidianAcrylic,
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

        let dual_pane = config.dual_pane;
        Self {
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
            palette_query: String::new(),
            palette_last_searched: String::new(),
            palette_results: Vec::new(),
            palette_selected: 0,
            palette_req_id: None,
            search_engine: SearchEngine::new(),
            shell_dock,
            icon_cache: WinIconCache::new(),
            watcher: DirWatcher::new(),
            glass_style,
            config,
            dwm_dirty: true,
            last_frame_time: Instant::now(),
            modal: ModalPrompt::None,
            status_toast: None,
        }
    }

    fn set_toast(&mut self, msg: impl Into<String>, color: Color32) {
        self.status_toast = Some((msg.into(), color, Instant::now()));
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
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(780.0, 82.0)));
        } else {
            self.shell_dock.desktop_mode = false;
            ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(1240.0, 780.0)));
        }
        self.dwm_dirty = true;
    }

    fn toggle_desktop_mode(&mut self, ctx: &egui::Context) {
        self.shell_dock.desktop_mode = !self.shell_dock.desktop_mode;
        if self.shell_dock.desktop_mode {
            self.shell_dock.standalone_mode = true;
            ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
            if self.shell_dock.standalone_mode {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(780.0, 82.0)));
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(1240.0, 780.0)));
            }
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

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let text_focused = ctx.wants_keyboard_input();

        ctx.input(|i| {
            let ctrl = i.modifiers.ctrl;
            let alt = i.modifiers.alt;
            let shift = i.modifiers.shift;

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
                if self.shortcuts_open {
                    self.shortcuts_open = false;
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

            if self.palette_open || !matches!(self.modal, ModalPrompt::None) || text_focused {
                return;
            }

            if i.key_pressed(Key::Questionmark) || (shift && i.key_pressed(Key::Slash)) {
                self.shortcuts_open = !self.shortcuts_open;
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
            } else if i.key_pressed(Key::Backspace) || (alt && i.key_pressed(Key::ArrowUp)) {
                self.panes[self.active_pane].active_mut().go_up(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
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
                        target: entry.path.clone(),
                        name: entry.name.clone(),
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
            } else if i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::J) {
                self.move_selection(self.active_pane, 1);
            } else if i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::K) {
                self.move_selection(self.active_pane, -1);
            } else if i.key_pressed(Key::Enter) {
                self.activate_focused(self.active_pane);
            }
        });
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
        if entry.is_dir() {
            self.panes[pane_idx].active_mut().navigate(
                PaneLocation::Dir(entry.path),
                self.config.show_hidden,
                self.config.sort_by,
                self.config.sort_order,
            );
        } else if let Err(err) = open_item(&entry.path) {
            self.set_toast(err, GlassPalette::ACCENT_ROSE);
        }
    }

    fn copy_selected(&mut self, pane_idx: usize, op: ClipboardOp) {
        let tab = self.panes[pane_idx].active();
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
            PaletteCommand::ToggleDesktopMode => self.toggle_desktop_mode(ctx),
            PaletteCommand::CycleGlassStyle => self.cycle_glass_style(ctx),
            PaletteCommand::SetViewMode(m) => self.config.view_mode = m,
            PaletteCommand::NewFolder => {
                self.modal = ModalPrompt::NewFolder {
                    pane: self.active_pane,
                    name: "New Folder".to_string(),
                };
            }
            PaletteCommand::OpenTerminal => {
                if let PaneLocation::Dir(p) = &self.panes[self.active_pane].active().location {
                    if let Err(e) = open_terminal(p) {
                        self.set_toast(e, GlassPalette::ACCENT_ROSE);
                    }
                }
            }
            PaletteCommand::GoThisPc => {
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
        // Transparent clear so Win32 DWM Acrylic/Mica shines through
        [0.0, 0.0, 0.0, 0.0]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.config.last_paths = self
            .panes
            .iter()
            .filter_map(|p| match &p.active().location {
                PaneLocation::Dir(path) => Some(path.clone()),
                PaneLocation::ThisPc => None,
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

        // Step springs and background pollers
        let mut animating = false;
        self.sidebar_spring.set_target(if self.sidebar_open { 1.0 } else { 0.0 });
        animating |= self.sidebar_spring.step(dt);

        self.dual_pane_spring.set_target(if self.config.dual_pane { 1.0 } else { 0.0 });
        animating |= self.dual_pane_spring.step(dt);

        self.palette_spring.set_target(if self.palette_open { 1.0 } else { 0.0 });
        animating |= self.palette_spring.step(dt);

        for s in &mut self.drive_bar_springs {
            animating |= s.step(dt);
        }
        for pane in &mut self.panes {
            animating |= pane.tab_pill_spring.step(dt);
            animating |= pane.active_mut().poll(dt);
            let focused_path = pane
                .active()
                .focused_idx
                .and_then(|i| pane.active().entries.get(i))
                .map(|e| e.path.clone());
            pane.preview.set_target(focused_path.as_deref());
            animating |= pane.preview.poll(ctx, dt);
        }
        animating |= self.shell_dock.step(dt);

        if let Some((id, results)) = self.search_engine.poll() {
            if self.palette_req_id == Some(id) {
                self.palette_results = results;
                self.palette_selected = 0;
                animating = true;
            }
        }

        // Expire toast after 3.2s
        if let Some((_, _, t0)) = &self.status_toast {
            if t0.elapsed() > Duration::from_millis(3200) {
                self.status_toast = None;
            } else {
                animating = true;
            }
        }

        // Standalone Shell Dock / Desktop Mode short-circuit
        if self.shell_dock.standalone_mode {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let out = if self.shell_dock.desktop_mode {
                        self.shell_dock.ui_desktop_shell(ui)
                    } else {
                        self.shell_dock.ui_dock_bar(ui, true)
                    };
                    self.handle_dock_output(ctx, out);
                });
            ctx.request_repaint_after(Duration::from_millis(if animating { 16 } else { 500 }));
            return;
        }

        // Top toolbar + controls
        egui::TopBottomPanel::top("top_toolbar")
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6)))
            .show(ctx, |ui| {
                self.ui_top_toolbar(ui, ctx);
            });

        // Bottom status bar + optional integrated Glass Dock
        egui::TopBottomPanel::bottom("bottom_bar")
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 4)))
            .show(ctx, |ui| {
                if self.config.dock_enabled {
                    let out = self.shell_dock.ui_dock_bar(ui, false);
                    self.handle_dock_output(ctx, out);
                    ui.add_space(2.0);
                }
                self.ui_status_bar(ui);
            });

        // Left spring-animated sidebar drawer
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

        // Main Central Explorer Area (single or dual pane)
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
                    let left_rect = Rect::from_min_size(avail.min, Vec2::new(left_w, avail.height()));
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

        // Ctrl+K Floating Fuzzy Command & File Search Palette
        if self.palette_spring.value > 0.02 {
            self.ui_command_palette(ctx);
        }

        // Modal prompts (Rename, New Folder, New File)
        self.ui_modals(ctx);

        // `?` Keyboard Shortcuts overlay
        if self.shortcuts_open {
            self.ui_shortcuts_overlay(ctx);
        }

        // Start Menu Glass overlay
        self.shell_dock.ui_start_menu_overlay(ctx);

        // Live directory change watcher for active pane
        let active_dir = match &self.panes[self.active_pane].active().location {
            PaneLocation::Dir(p) => Some(p.clone()),
            PaneLocation::ThisPc => None,
        };
        self.watcher.watch(active_dir.as_deref());
        if self.watcher.poll_changed() {
            self.panes[self.active_pane].active_mut().load_current(
                self.config.show_hidden,
                self.config.sort_by,
                self.config.sort_order,
            );
        }

        if animating {
            ctx.request_repaint();
        } else if self.config.dock_enabled {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

impl GlassExplorerApp {
    fn handle_dock_output(&mut self, ctx: &egui::Context, out: DockOutput) {
        match out {
            DockOutput::None => {}
            DockOutput::OpenExplorer => {
                if self.shell_dock.standalone_mode {
                    self.toggle_standalone_dock(ctx);
                }
            }
            DockOutput::ToggleDesktopMode => {
                self.toggle_desktop_mode(ctx);
            }
            DockOutput::LaunchApp(idx) => {
                self.shell_dock.launch_app(idx);
            }
            DockOutput::OpenPinnedPath(idx) => {
                if let Some((_, path)) = self.shell_dock.pinned_folders.get(idx).cloned() {
                    if self.shell_dock.standalone_mode {
                        self.toggle_standalone_dock(ctx);
                    }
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

    fn ui_top_toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let rect = ui.available_rect_before_wrap();
        let bar_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 38.0));
        draw_glass_panel(
            ui.painter(),
            bar_rect,
            10,
            GlassPalette::PANEL_DARK,
            GlassPalette::RIM_SUBTLE,
            true,
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bar_rect.shrink2(Vec2::new(10.0, 4.0))), |ui| {
            ui.horizontal_centered(|ui| {
                if ui
                    .selectable_label(self.sidebar_open, "☰")
                    .on_hover_text("Toggle Sidebar (Ctrl+B)")
                    .clicked()
                {
                    self.sidebar_open = !self.sidebar_open;
                }

                ui.separator();

                // View modes
                for (mode, label, tip) in [
                    (ViewMode::List, "≡ List", "List View"),
                    (ViewMode::Grid, "⊞ Grid", "Grid View"),
                    (ViewMode::SplitPreview, "◫ Preview", "Split Preview View"),
                ] {
                    if ui
                        .selectable_label(self.config.view_mode == mode, label)
                        .on_hover_text(tip)
                        .clicked()
                    {
                        self.config.view_mode = mode;
                    }
                }

                ui.separator();

                if ui
                    .selectable_label(self.config.dual_pane, "◫ Dual")
                    .on_hover_text("Dual Pane (Ctrl+\\)")
                    .clicked()
                {
                    self.config.dual_pane = !self.config.dual_pane;
                }

                if ui
                    .selectable_label(self.config.show_hidden, "👁 Hidden")
                    .on_hover_text("Toggle Hidden Files")
                    .clicked()
                {
                    self.config.show_hidden = !self.config.show_hidden;
                    for p in &mut self.panes {
                        p.active_mut().load_current(
                            self.config.show_hidden,
                            self.config.sort_by,
                            self.config.sort_order,
                        );
                    }
                }

                // Ctrl+K search trigger pill
                if ui
                    .button(RichText::new("🔍 Search / Command (Ctrl+K)").color(GlassPalette::ACCENT_CYAN))
                    .clicked()
                {
                    self.palette_open = true;
                    self.palette_query.clear();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button("?")
                        .on_hover_text("Keyboard Shortcuts (?)")
                        .clicked()
                    {
                        self.shortcuts_open = !self.shortcuts_open;
                    }

                    if ui
                        .button(format!("✦ {}", self.glass_style.label()))
                        .on_hover_text("Cycle Win32 DWM Glass Material")
                        .clicked()
                    {
                        self.cycle_glass_style(ctx);
                    }

                    if ui
                        .button("⤢ Shell Dock")
                        .on_hover_text("Switch to Standalone Glass Shell Dock")
                        .clicked()
                    {
                        self.toggle_standalone_dock(ctx);
                    }

                    if ui
                        .selectable_label(self.config.dock_enabled, "Dock")
                        .on_hover_text("Toggle Bottom Dock Strip (Ctrl+D)")
                        .clicked()
                    {
                        self.config.dock_enabled = !self.config.dock_enabled;
                    }
                });
            });
        });
        ui.allocate_space(Vec2::new(rect.width(), 38.0));
    }

    fn ui_sidebar(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_rect_before_wrap();
        draw_glass_panel(
            ui.painter(),
            avail,
            10,
            GlassPalette::PANEL_DARK,
            GlassPalette::RIM_SUBTLE,
            true,
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(avail.shrink(8.0)), |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.label(
                    RichText::new("QUICK ACCESS")
                        .size(10.0)
                        .strong()
                        .color(GlassPalette::TEXT_MUTED),
                );
                ui.add_space(4.0);

                let is_this_pc =
                    self.panes[self.active_pane].active().location == PaneLocation::ThisPc;
                if ui
                    .selectable_label(is_this_pc, "💻  This PC")
                    .clicked()
                {
                    self.panes[self.active_pane].active_mut().navigate(
                        PaneLocation::ThisPc,
                        self.config.show_hidden,
                        self.config.sort_by,
                        self.config.sort_order,
                    );
                }

                let bookmarks = self.config.bookmarks.clone();
                for bm in bookmarks {
                    let active = matches!(
                        &self.panes[self.active_pane].active().location,
                        PaneLocation::Dir(p) if p == &bm.path
                    );
                    if ui
                        .selectable_label(active, format!("📁  {}", bm.name))
                        .clicked()
                    {
                        self.panes[self.active_pane].active_mut().navigate(
                            PaneLocation::Dir(bm.path),
                            self.config.show_hidden,
                            self.config.sort_by,
                            self.config.sort_order,
                        );
                    }
                }

                ui.add_space(12.0);
                ui.label(
                    RichText::new("DRIVES")
                        .size(10.0)
                        .strong()
                        .color(GlassPalette::TEXT_MUTED),
                );
                ui.add_space(4.0);

                let drives = self.drives.clone();
                for (i, d) in drives.iter().enumerate() {
                    let active = matches!(
                        &self.panes[self.active_pane].active().location,
                        PaneLocation::Dir(p) if p == &d.root
                    );
                    if ui
                        .selectable_label(active, format!("🖴  {}", d.display_name()))
                        .clicked()
                    {
                        self.panes[self.active_pane].active_mut().navigate(
                            PaneLocation::Dir(d.root.clone()),
                            self.config.show_hidden,
                            self.config.sort_by,
                            self.config.sort_order,
                        );
                    }
                    let bar_rect = ui.allocate_space(Vec2::new(ui.available_width(), 5.0)).1;
                    let anim_ratio = self
                        .drive_bar_springs
                        .get(i)
                        .map(|s| s.value)
                        .unwrap_or_else(|| d.used_fraction());
                    draw_storage_bar(ui.painter(), bar_rect, d.used_fraction(), anim_ratio);
                    ui.add_space(4.0);
                }
            });
        });
    }

    fn ui_pane(&mut self, ui: &mut egui::Ui, pane_idx: usize, rect: Rect) {
        let is_active_pane = self.active_pane == pane_idx;
        let border = if is_active_pane {
            Color32::from_rgba_unmultiplied(56, 189, 248, 85)
        } else {
            GlassPalette::RIM_SUBTLE
        };
        draw_glass_panel(
            ui.painter(),
            rect,
            12,
            GlassPalette::PANEL_DARK,
            border,
            true,
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink(8.0)), |ui| {
            // Detect click anywhere in pane to focus it
            if ui.rect_contains_pointer(rect)
                && ui.input(|i| i.pointer.any_pressed())
            {
                self.active_pane = pane_idx;
            }

            // 1. Tab Bar
            self.ui_pane_tabs(ui, pane_idx);
            ui.add_space(4.0);

            // 2. Navigation + Breadcrumb Bar
            self.ui_pane_breadcrumbs(ui, pane_idx);
            ui.add_space(6.0);

            // 3. Content Area (This PC or File View)
            let is_this_pc = self.panes[pane_idx].active().location == PaneLocation::ThisPc;
            if is_this_pc {
                self.ui_this_pc(ui, pane_idx);
            } else {
                match self.config.view_mode {
                    ViewMode::List => self.ui_file_list(ui, pane_idx),
                    ViewMode::Grid => self.ui_file_grid(ui, pane_idx),
                    ViewMode::SplitPreview => {
                        let avail = ui.available_rect_before_wrap();
                        let left_w = (avail.width() * 0.56).max(200.0);
                        let left_rect = Rect::from_min_size(avail.min, Vec2::new(left_w, avail.height()));
                        let right_rect = Rect::from_min_size(
                            Pos2::new(avail.min.x + left_w + 8.0, avail.min.y),
                            Vec2::new((avail.width() - left_w - 8.0).max(120.0), avail.height()),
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
            let tab_count = self.panes[pane_idx].tabs.len();
            let active_tab = self.panes[pane_idx].active_tab;
            let mut switch_to = None;
            let mut close_idx = None;

            // Draw spring-animated active tab pill behind tabs
            let pill_rect = self.panes[pane_idx].tab_pill_spring.rect();
            draw_glow_pill(ui.painter(), pill_rect, GlassPalette::ACCENT_CYAN, 0.85);

            for idx in 0..tab_count {
                let title = self.panes[pane_idx].tabs[idx].location.title();
                let is_active = idx == active_tab;
                let resp = ui.selectable_label(
                    false,
                    RichText::new(format!("  {}  ", title)).size(12.0).color(if is_active {
                        GlassPalette::TEXT_PRIMARY
                    } else {
                        GlassPalette::TEXT_SECONDARY
                    }),
                );
                if is_active {
                    self.panes[pane_idx].tab_pill_spring.set_target(resp.rect);
                }
                if resp.clicked() {
                    switch_to = Some(idx);
                }
                if tab_count > 1 && ui.small_button("×").clicked() {
                    close_idx = Some(idx);
                }
            }

            if ui.small_button("+").on_hover_text("New Tab (Ctrl+T)").clicked() {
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
        ui.horizontal(|ui| {
            let can_back = !self.panes[pane_idx].active().back_stack.is_empty();
            let can_fwd = !self.panes[pane_idx].active().forward_stack.is_empty();

            if ui.add_enabled(can_back, egui::Button::new("◀")).clicked() {
                self.panes[pane_idx].active_mut().go_back(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            }
            if ui.add_enabled(can_fwd, egui::Button::new("▶")).clicked() {
                self.panes[pane_idx].active_mut().go_forward(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            }
            if ui.button("▲").on_hover_text("Up (Backspace)").clicked() {
                self.panes[pane_idx].active_mut().go_up(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            }
            if ui.button("↻").on_hover_text("Refresh (F5)").clicked() {
                self.panes[pane_idx].active_mut().load_current(
                    self.config.show_hidden,
                    self.config.sort_by,
                    self.config.sort_order,
                );
            }

            if self.panes[pane_idx].editing_path {
                let resp = ui.add(
                    TextEdit::singleline(&mut self.panes[pane_idx].path_input)
                        .desired_width(ui.available_width() - 60.0),
                );
                resp.request_focus();
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    let p = PathBuf::from(self.panes[pane_idx].path_input.trim());
                    self.panes[pane_idx].editing_path = false;
                    if p.exists() {
                        self.panes[pane_idx].active_mut().navigate(
                            PaneLocation::Dir(p),
                            self.config.show_hidden,
                            self.config.sort_by,
                            self.config.sort_order,
                        );
                    } else {
                        self.set_toast("Path does not exist", GlassPalette::ACCENT_ROSE);
                    }
                }
            } else {
                let loc = self.panes[pane_idx].active().location.clone();
                if ui.button("💻").on_hover_text("This PC").clicked() {
                    self.panes[pane_idx].active_mut().navigate(
                        PaneLocation::ThisPc,
                        self.config.show_hidden,
                        self.config.sort_by,
                        self.config.sort_order,
                    );
                }
                if let PaneLocation::Dir(path) = loc {
                    let mut accum = PathBuf::new();
                    for comp in path.components() {
                        accum.push(comp.as_os_str());
                        let label = comp.as_os_str().to_string_lossy().to_string();
                        let display = if label == "\\" { continue } else { label };
                        ui.label(RichText::new("›").color(GlassPalette::TEXT_MUTED));
                        let target = accum.clone();
                        if ui.button(display).clicked() {
                            self.panes[pane_idx].active_mut().navigate(
                                PaneLocation::Dir(target),
                                self.config.show_hidden,
                                self.config.sort_by,
                                self.config.sort_order,
                            );
                        }
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("✎").on_hover_text("Edit Path (Ctrl+L)").clicked() {
                        self.panes[pane_idx].editing_path = true;
                        self.panes[pane_idx].path_input = match &self.panes[pane_idx].active().location {
                            PaneLocation::ThisPc => String::new(),
                            PaneLocation::Dir(p) => p.display().to_string(),
                        };
                    }
                });
            }
        });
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
                    draw_glass_panel(
                        ui.painter(),
                        rect,
                        12,
                        if hovered {
                            Color32::from_rgba_unmultiplied(32, 42, 62, 200)
                        } else {
                            GlassPalette::PANEL_CARD
                        },
                        if hovered {
                            GlassPalette::ACCENT_CYAN
                        } else {
                            GlassPalette::RIM_SUBTLE
                        },
                        true,
                    );

                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink(12.0)), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("🖴").size(24.0).color(GlassPalette::ACCENT_CYAN));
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
        // Sort header bar
        ui.horizontal(|ui| {
            for (col, label) in [
                (SortBy::Name, "Name"),
                (SortBy::Modified, "Modified"),
                (SortBy::Extension, "Type"),
                (SortBy::Size, "Size"),
            ] {
                let active = self.config.sort_by == col;
                let arrow = if active {
                    if self.config.sort_order == SortOrder::Ascending {
                        " ▲"
                    } else {
                        " ▼"
                    }
                } else {
                    ""
                };
                if ui.selectable_label(active, format!("{label}{arrow}")).clicked() {
                    if active {
                        self.config.sort_order = match self.config.sort_order {
                            SortOrder::Ascending => SortOrder::Descending,
                            SortOrder::Descending => SortOrder::Ascending,
                        };
                    } else {
                        self.config.sort_by = col;
                        self.config.sort_order = SortOrder::Ascending;
                    }
                    sort_entries(
                        &mut self.panes[pane_idx].active_mut().entries,
                        self.config.sort_by,
                        self.config.sort_order,
                    );
                }
            }
        });
        ui.separator();

        if let Some(err) = &self.panes[pane_idx].active().error {
            ui.label(RichText::new(err).color(GlassPalette::ACCENT_ROSE));
            return;
        }

        let entries = self.panes[pane_idx].active().entries.clone();
        let stagger_t = self.panes[pane_idx].active().stagger_elapsed;
        let focused = self.panes[pane_idx].active().focused_idx;
        let selected = self.panes[pane_idx].active().selected.clone();
        let scroll_to = self.panes[pane_idx].active().scroll_to_focused;
        self.panes[pane_idx].active_mut().scroll_to_focused = false;

        let mut click_action: Option<(usize, bool, bool)> = None;
        let mut double_click: Option<usize> = None;
        let mut ctx_action: Option<ContextAction> = None;

        // Draw gliding selection pill
        let pill_rect = self.panes[pane_idx].active().selection_spring.rect();
        draw_glow_pill(ui.painter(), pill_rect, GlassPalette::ACCENT_CYAN, 0.75);

        egui::ScrollArea::vertical()
            .id_salt(("file_list", pane_idx))
            .auto_shrink([false, false])
            .show_rows(ui, 26.0, entries.len(), |ui, row_range| {
                for idx in row_range {
                    let e = &entries[idx];
                    let reveal = stagger_progress(stagger_t, idx, 0.012, 0.16);
                    let row_w = ui.available_width();
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 26.0), Sense::click());

                    let is_sel = selected.contains(&idx);
                    let is_foc = focused == Some(idx);
                    if is_foc {
                        self.panes[pane_idx].active_mut().selection_spring.set_target(rect);
                        if scroll_to {
                            resp.scroll_to_me(Some(Align::Center));
                        }
                    }

                    if resp.hovered() && !is_sel {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(6),
                            Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                        );
                    }

                    let alpha = (reveal * 255.0).round().clamp(0.0, 255.0) as u8;
                    let icon = entry_glyph(e);
                    let icon_col = entry_color(e);
                    let shift_x = (1.0 - reveal) * 10.0;

                    if let Some(tex) = self.icon_cache.get_icon(ui.ctx(), &e.path, e.is_dir()) {
                        let icon_rect = Rect::from_center_size(
                            Pos2::new(rect.min.x + 18.0 + shift_x, rect.center().y),
                            Vec2::splat(16.0),
                        );
                        ui.painter().image(
                            tex.id(),
                            icon_rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::from_white_alpha(alpha),
                        );
                    } else {
                        ui.painter().text(
                            Pos2::new(rect.min.x + 12.0 + shift_x, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            icon,
                            egui::FontId::proportional(14.0),
                            icon_col.gamma_multiply(reveal),
                        );
                    }
                    ui.painter().text(
                        Pos2::new(rect.min.x + 36.0 + shift_x, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &e.name,
                        egui::FontId::proportional(13.0),
                        Color32::from_rgba_unmultiplied(238, 242, 249, alpha),
                    );
                    let kind_label = if e.is_dir() {
                        "Folder".to_string()
                    } else if e.extension.is_empty() {
                        "File".to_string()
                    } else {
                        e.extension.to_uppercase()
                    };
                    ui.painter().text(
                        Pos2::new(rect.max.x - 195.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        &e.modified_str,
                        egui::FontId::proportional(11.5),
                        GlassPalette::TEXT_MUTED,
                    );
                    ui.painter().text(
                        Pos2::new(rect.max.x - 105.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        kind_label,
                        egui::FontId::proportional(11.0),
                        GlassPalette::TEXT_MUTED,
                    );
                    ui.painter().text(
                        Pos2::new(rect.max.x - 12.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        e.format_size(),
                        egui::FontId::monospace(11.5),
                        GlassPalette::TEXT_SECONDARY,
                    );

                    if resp.clicked() {
                        let mods = ui.input(|i| i.modifiers);
                        click_action = Some((idx, mods.ctrl, mods.shift));
                    }
                    if resp.double_clicked() {
                        double_click = Some(idx);
                    }
                    resp.context_menu(|ui| {
                        ctx_action = self.ui_entry_context_menu(ui, pane_idx, e);
                    });
                }
            });

        self.apply_list_interactions(pane_idx, click_action, double_click, ctx_action);
    }

    fn ui_file_grid(&mut self, ui: &mut egui::Ui, pane_idx: usize) {
        let entries = self.panes[pane_idx].active().entries.clone();
        let selected = self.panes[pane_idx].active().selected.clone();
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

                        ui.painter().text(
                            Pos2::new(rect.center().x, rect.min.y + 30.0),
                            egui::Align2::CENTER_CENTER,
                            entry_glyph(e),
                            egui::FontId::proportional(28.0),
                            entry_color(e),
                        );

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
                        resp.context_menu(|ui| {
                            ctx_action = self.ui_entry_context_menu(ui, pane_idx, e);
                        });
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
                } else if let Err(e) = open_item(&p) {
                    self.set_toast(e, GlassPalette::ACCENT_ROSE);
                }
            }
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
        ui.horizontal(|ui| {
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
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some((msg, col, _)) = &self.status_toast {
                    ui.label(RichText::new(msg).size(11.5).color(*col));
                }
            });
        });
    }

    fn ui_command_palette(&mut self, ctx: &egui::Context) {
        let t = self.palette_spring.value;
        let screen = ctx.screen_rect();
        let width = (screen.width() * 0.56).clamp(360.0, 640.0);
        let height = 380.0 * t;
        let rect = Rect::from_center_size(
            Pos2::new(screen.center().x, screen.min.y + 90.0 + height * 0.5),
            Vec2::new(width, height),
        );

        egui::Area::new(egui::Id::new("cmd_palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                ui.set_min_size(rect.size());
                ui.set_max_size(rect.size());
                draw_glass_panel(
                    ui.painter(),
                    rect,
                    14,
                    Color32::from_rgba_unmultiplied(12, 16, 26, 240),
                    GlassPalette::ACCENT_CYAN,
                    true,
                );

                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink(14.0)), |ui| {
                    let resp = ui.add(
                        TextEdit::singleline(&mut self.palette_query)
                            .hint_text("Type a command or fuzzy-search files...")
                            .desired_width(ui.available_width()),
                    );
                    resp.request_focus();

                    // Trigger background file search if query changed
                    if self.palette_query != self.palette_last_searched {
                        self.palette_last_searched = self.palette_query.clone();
                        if self.palette_query.trim().len() >= 2 {
                            let root = match &self.panes[self.active_pane].active().location {
                                PaneLocation::Dir(p) => p.clone(),
                                PaneLocation::ThisPc => PathBuf::from("C:\\"),
                            };
                            self.palette_req_id =
                                Some(self.search_engine.search(root, self.palette_query.clone(), 24, 5));
                        } else {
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
                        for (_score, name, desc, cmd) in cmds.iter().take(6) {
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

                        if !self.palette_results.is_empty() {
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
                            if ui.button("Create").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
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
                            if ui.button("Create").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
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
                            if ui.button("Rename").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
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
                ModalPrompt::None => {}
            }
        }
    }

    fn ui_shortcuts_overlay(&mut self, ctx: &egui::Context) {
        egui::Window::new("Keyboard Shortcuts")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                for (k, desc) in [
                    ("Ctrl + K", "Fuzzy Command & File Search Palette"),
                    ("Ctrl + T / W / Tab", "New / Close / Cycle Tabs"),
                    ("Ctrl + \\", "Toggle Dual Pane"),
                    ("Ctrl + B", "Toggle Sidebar Drawer"),
                    ("Ctrl + D", "Toggle Glass Dock Strip"),
                    ("Ctrl + L", "Edit Path / Breadcrumb"),
                    ("Ctrl + Shift + N", "New Folder"),
                    ("Ctrl + C / X / V", "Copy / Cut / Paste"),
                    ("F2 / Del / Shift+Del", "Rename / Recycle / Permanent Delete"),
                    ("Alt+Left / Right / Backspace", "Back / Forward / Up"),
                    ("?", "Toggle this Shortcuts Overlay"),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{:<24}", k))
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
    OpenInNewTab(PathBuf),
    OpenWith(PathBuf),
    Cut,
    Copy,
    Paste,
    Rename(PathBuf, String),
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
            "zip" | "7z" | "rar" | "tar" | "gz" => "📦",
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
            "zip" | "7z" | "rar" => GlassPalette::ACCENT_INDIGO,
            _ => GlassPalette::TEXT_SECONDARY,
        }
    }
}
