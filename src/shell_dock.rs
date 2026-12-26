//! Glass Shell Dock with MacDesk-style 3-zone layout (Start/Pinned | Running Windows | System),
//! live clock, Start Menu indexer, and two-step confirm Power Menu.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Color32, Pos2, Rect, Sense, Vec2};

use crate::actions::open_item;
use crate::animations::Spring;
use crate::dynamic_island::IslandModeTarget;
use crate::glass_theme::{draw_glass_panel, draw_glow_pill, draw_liquid_glass_panel, GlassPalette};
use crate::win_shell::{
    close_window, enumerate_running_windows, index_start_menu_apps, minimize_window,
    toggle_focus_window, RunningWindow, StartMenuApp,
};

#[derive(Debug, Clone)]
pub struct DockApp {
    pub id: String,
    pub label: String,
    pub glyph: String,
    pub accent: Color32,
    pub command: String,
    pub args: Vec<String>,
    pub scale_spring: Spring,
}

impl DockApp {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        glyph: impl Into<String>,
        accent: Color32,
        command: impl Into<String>,
        args: Vec<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            glyph: glyph.into(),
            accent,
            command: command.into(),
            args,
            scale_spring: Spring::bouncy(1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Lock,
    Sleep,
    Restart,
    Shutdown,
}

impl PowerAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Lock => "Lock",
            Self::Sleep => "Sleep",
            Self::Restart => "Restart",
            Self::Shutdown => "Shutdown",
        }
    }

    pub fn needs_confirm(self) -> bool {
        matches!(self, Self::Restart | Self::Shutdown)
    }

    pub fn execute(self) {
        #[cfg(target_os = "windows")]
        {
            match self {
                Self::Lock => {
                    let _ = std::process::Command::new("rundll32.exe")
                        .args(["user32.dll,LockWorkStation"])
                        .spawn();
                }
                Self::Sleep => {
                    let _ = std::process::Command::new("rundll32.exe")
                        .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                        .spawn();
                }
                Self::Restart => {
                    let _ = std::process::Command::new("shutdown.exe")
                        .args(["/r", "/t", "0"])
                        .spawn();
                }
                Self::Shutdown => {
                    let _ = std::process::Command::new("shutdown.exe")
                        .args(["/s", "/t", "0"])
                        .spawn();
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockOutput {
    None,
    OpenExplorer,
    SwitchMode(IslandModeTarget),
    ToggleDesktopMode,
    OpenQuickSearch,
    OpenShellSettings,
    LaunchApp(usize),
    OpenPinnedPath(usize),
}

pub struct ShellDock {
    pub apps: Vec<DockApp>,
    pub pinned_folders: Vec<(String, PathBuf)>,
    pub desktop_mode: bool,
    pub standalone_mode: bool,
    pub dock_expand_spring: Spring,
    pub last_clock_str: String,
    pub last_date_str: String,
    pub running_windows: Vec<RunningWindow>,
    pub start_apps: Vec<StartMenuApp>,
    pub start_menu_open: bool,
    pub start_query: String,
    pub pending_power_confirm: Option<PowerAction>,
    last_win_refresh: Instant,
}

impl ShellDock {
    pub fn new() -> Self {
        let apps = vec![
            DockApp::new(
                "explorer",
                "Files (Ctrl+1)",
                "📁",
                GlassPalette::ACCENT_CYAN,
                "__mode_files__",
                vec![],
            ),
            DockApp::new(
                "tasks",
                "Tasks (Ctrl+2)",
                "⚡",
                GlassPalette::ACCENT_ROSE,
                "__mode_tasks__",
                vec![],
            ),
            DockApp::new(
                "cleaner",
                "Cleaner (Ctrl+3)",
                "🧹",
                GlassPalette::ACCENT_EMERALD,
                "__mode_cleaner__",
                vec![],
            ),
            DockApp::new(
                "launchpad",
                "Launchpad (Ctrl+4)",
                "⊞",
                GlassPalette::ACCENT_INDIGO,
                "__mode_launchpad__",
                vec![],
            ),
            DockApp::new(
                "terminal",
                "Terminal",
                ">_",
                GlassPalette::ACCENT_AMBER,
                "powershell.exe",
                vec!["-NoExit".into()],
            ),
            DockApp::new(
                "notepad",
                "Notepad",
                "📝",
                Color32::from_rgb(167, 139, 250),
                "notepad.exe",
                vec![],
            ),
        ];

        let mut dock = Self {
            apps,
            pinned_folders: Vec::new(),
            desktop_mode: false,
            standalone_mode: false,
            dock_expand_spring: Spring::smooth(0.0),
            last_clock_str: String::new(),
            last_date_str: String::new(),
            running_windows: Vec::new(),
            start_apps: index_start_menu_apps(),
            start_menu_open: false,
            start_query: String::new(),
            pending_power_confirm: None,
            last_win_refresh: Instant::now() - Duration::from_secs(2),
        };
        dock.refresh_clock();
        dock
    }

    pub fn step(&mut self, dt: f32) -> bool {
        self.refresh_clock();
        if self.last_win_refresh.elapsed() >= Duration::from_millis(700) {
            self.last_win_refresh = Instant::now();
            self.running_windows = enumerate_running_windows("Rust-Glass Suite");
        }
        self.dock_expand_spring
            .set_target(if self.standalone_mode { 1.0 } else { 0.0 });
        let mut animating = self.dock_expand_spring.step(dt);
        for app in &mut self.apps {
            if app.scale_spring.step(dt) {
                animating = true;
            }
        }
        animating
    }

    pub fn refresh_clock(&mut self) {
        let (h, m, s, yr, mo, d) = local_time_hms_ymd();
        self.last_clock_str = format!("{:02}:{:02}:{:02}", h, m, s);
        self.last_date_str = format!("{:04}-{:02}-{:02}", yr, mo, d);
    }

    pub fn launch_app(&self, idx: usize) {
        let Some(app) = self.apps.get(idx) else {
            return;
        };
        if app.command.starts_with("__") {
            return;
        }
        #[cfg(target_os = "windows")]
        {
            if app.command.ends_with(':') {
                let _ = std::process::Command::new("cmd")
                    .args(["/C", "start", "", &app.command])
                    .spawn();
            } else {
                let _ = std::process::Command::new(&app.command)
                    .args(&app.args)
                    .spawn();
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = std::process::Command::new(&app.command)
                .args(&app.args)
                .spawn();
        }
    }

    /// Render the floating Liquid Glass 3-zone dock bar:
    /// `[Start + Pinned Apps] | [Running Windows (EnumWindows)] | [System Controls + Clock]`.
    pub fn ui_dock_bar(
        &mut self,
        ui: &mut egui::Ui,
        is_standalone: bool,
        active_mode: IslandModeTarget,
    ) -> DockOutput {
        let mut out = DockOutput::None;
        let bar_h = if is_standalone { 62.0 } else { 52.0 };
        let avail = ui.available_rect_before_wrap();
        let bar_w = (avail.width() - 20.0).clamp(380.0, 1280.0);
        let bar_rect = Rect::from_center_size(
            Pos2::new(avail.center().x, avail.min.y + bar_h * 0.5 + 3.0),
            Vec2::new(bar_w, bar_h),
        );

        draw_liquid_glass_panel(
            ui.painter(),
            bar_rect,
            18,
            Color32::from_rgba_unmultiplied(11, 15, 24, 214),
            GlassPalette::RIM_LIGHT,
            GlassPalette::ACCENT_CYAN,
            if is_standalone { 1.0 } else { 0.65 },
        );

        let inner = bar_rect.shrink2(Vec2::new(14.0, 6.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.horizontal_centered(|ui| {
                // Zone 1: Start Menu Button + Pinned Suite/Apps
                let start_btn = ui
                    .selectable_label(
                        self.start_menu_open,
                        egui::RichText::new("Start")
                            .strong()
                            .size(12.5)
                            .color(GlassPalette::ACCENT_CYAN),
                    )
                    .on_hover_text("Start Menu & Power");
                if start_btn.clicked() {
                    self.start_menu_open = !self.start_menu_open;
                    self.pending_power_confirm = None;
                }

                ui.separator();

                for (idx, app) in self.apps.iter_mut().enumerate() {
                    let base_size = if is_standalone { 38.0 } else { 32.0 };
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(base_size + 8.0, base_size), Sense::click());
                    let hovered = resp.hovered();
                    let is_active = matches!(
                        (app.command.as_str(), active_mode),
                        ("__mode_files__", IslandModeTarget::Files)
                            | ("__mode_tasks__", IslandModeTarget::Tasks)
                            | ("__mode_cleaner__", IslandModeTarget::Cleaner)
                            | ("__mode_launchpad__", IslandModeTarget::Launchpad)
                    );
                    app.scale_spring.set_target(if hovered { 1.22 } else { 1.0 });
                    let s = app.scale_spring.value;
                    let lift = (s - 1.0) * 12.0;
                    let icon_rect = Rect::from_center_size(
                        Pos2::new(rect.center().x, rect.center().y - lift),
                        Vec2::splat(base_size * s),
                    );

                    if hovered || is_active {
                        draw_glow_pill(
                            ui.painter(),
                            icon_rect,
                            app.accent,
                            if hovered { 0.95 } else { 0.55 },
                        );
                    } else {
                        draw_glass_panel(
                            ui.painter(),
                            icon_rect,
                            10,
                            Color32::from_rgba_unmultiplied(255, 255, 255, 12),
                            GlassPalette::RIM_SUBTLE,
                            false,
                        );
                    }

                    ui.painter().text(
                        icon_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        &app.glyph,
                        egui::FontId::proportional(14.5 * s),
                        if hovered || is_active {
                            Color32::WHITE
                        } else {
                            app.accent
                        },
                    );

                    // Active dot indicator under running/active suite mode
                    if is_active {
                        ui.painter().circle_filled(
                            Pos2::new(rect.center().x, rect.max.y + 1.5),
                            2.2,
                            app.accent,
                        );
                    }

                    if resp.on_hover_text(&app.label).clicked() {
                        out = match app.command.as_str() {
                            "__mode_files__" | "__internal_explorer__" => {
                                DockOutput::SwitchMode(IslandModeTarget::Files)
                            }
                            "__mode_tasks__" => DockOutput::SwitchMode(IslandModeTarget::Tasks),
                            "__mode_cleaner__" => DockOutput::SwitchMode(IslandModeTarget::Cleaner),
                            "__mode_launchpad__" => {
                                DockOutput::SwitchMode(IslandModeTarget::Launchpad)
                            }
                            _ => DockOutput::LaunchApp(idx),
                        };
                    }
                }

                // Zone 2: Live Running Windows Taskbar (EnumWindows)
                if !self.running_windows.is_empty() {
                    ui.separator();
                    let max_wins = ((bar_w - 560.0).max(120.0) / 124.0) as usize;
                    for win in self.running_windows.iter().take(max_wins.clamp(1, 6)) {
                        let short: String = win.title.chars().take(13).collect();
                        let label = if win.minimized {
                            format!("▫ {short}")
                        } else {
                            format!("▪ {short}")
                        };
                        let w_resp = ui
                            .selectable_label(!win.minimized, egui::RichText::new(label).size(11.0))
                            .on_hover_text(&win.title);
                        if w_resp.clicked() {
                            toggle_focus_window(win.hwnd, win.minimized);
                        }
                        w_resp.context_menu(|ui| {
                            if ui.button("Focus / Restore").clicked() {
                                toggle_focus_window(win.hwnd, win.minimized);
                                ui.close_menu();
                            }
                            if ui.button("Minimize").clicked() {
                                minimize_window(win.hwnd);
                                ui.close_menu();
                            }
                            if ui.button("Close Window").clicked() {
                                close_window(win.hwnd);
                                ui.close_menu();
                            }
                        });
                    }
                }

                // Zone 3: System Tools & Live Clock
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.vertical(|ui| {
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(&self.last_clock_str)
                                .monospace()
                                .strong()
                                .size(if is_standalone { 14.5 } else { 13.0 })
                                .color(GlassPalette::TEXT_PRIMARY),
                        );
                        ui.label(
                            egui::RichText::new(&self.last_date_str)
                                .size(9.5)
                                .color(GlassPalette::TEXT_MUTED),
                        );
                    });

                    ui.separator();

                    if ui
                        .button(egui::RichText::new("Settings").size(11.0))
                        .on_hover_text("Shell Settings & Winlogon Guide")
                        .clicked()
                    {
                        out = DockOutput::OpenShellSettings;
                    }

                    let desktop_btn = ui.selectable_label(
                        self.desktop_mode,
                        egui::RichText::new(if self.desktop_mode { "Desktop On" } else { "Desktop" })
                            .size(11.0),
                    );
                    if desktop_btn.on_hover_text("Desktop Shell Mode (Ctrl+5)").clicked() {
                        out = DockOutput::ToggleDesktopMode;
                    }

                    if is_standalone {
                        if ui
                            .button(egui::RichText::new("Explorer").size(11.0))
                            .clicked()
                        {
                            out = DockOutput::OpenExplorer;
                        }
                    }

                    if ui
                        .button(egui::RichText::new("Find").size(11.0).color(GlassPalette::ACCENT_CYAN))
                        .on_hover_text("Instant Search & Commands (Ctrl+K)")
                        .clicked()
                    {
                        out = DockOutput::OpenQuickSearch;
                    }
                });
            });
        });

        out
    }

    /// Render the floating Liquid Glass Start Menu overlay with app search & safe two-step Power Menu.
    pub fn ui_start_menu_overlay(&mut self, ctx: &egui::Context) -> DockOutput {
        let mut out = DockOutput::None;
        if !self.start_menu_open {
            return out;
        }
        let mut launch_path: Option<PathBuf> = None;
        let mut close_menu = false;

        egui::Window::new("Start Menu")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::LEFT_BOTTOM, Vec2::new(16.0, -76.0))
            .fixed_size(Vec2::new(380.0, 448.0))
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                draw_liquid_glass_panel(
                    ui.painter(),
                    rect,
                    18,
                    Color32::from_rgba_unmultiplied(12, 16, 26, 236),
                    GlassPalette::RIM_LIGHT,
                    GlassPalette::ACCENT_CYAN,
                    1.0,
                );
                let inner = rect.shrink(14.0);
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Rust-Glass Start")
                                .strong()
                                .size(13.5)
                                .color(GlassPalette::ACCENT_CYAN),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                close_menu = true;
                            }
                            if ui.small_button("Launchpad").clicked() {
                                out = DockOutput::SwitchMode(IslandModeTarget::Launchpad);
                                close_menu = true;
                            }
                        });
                    });

                    ui.add_space(6.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.start_query)
                            .hint_text("Search installed Windows apps...")
                            .desired_width(f32::INFINITY),
                    );
                    resp.request_focus();

                    // Quick Suite Shortcuts strip
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.small_button("Files").clicked() {
                            out = DockOutput::SwitchMode(IslandModeTarget::Files);
                            close_menu = true;
                        }
                        if ui.small_button("Tasks").clicked() {
                            out = DockOutput::SwitchMode(IslandModeTarget::Tasks);
                            close_menu = true;
                        }
                        if ui.small_button("Cleaner").clicked() {
                            out = DockOutput::SwitchMode(IslandModeTarget::Cleaner);
                            close_menu = true;
                        }
                        if ui.small_button("Shell Settings").clicked() {
                            out = DockOutput::OpenShellSettings;
                            close_menu = true;
                        }
                    });

                    ui.add_space(6.0);
                    ui.separator();

                    let q = self.start_query.trim().to_lowercase();
                    let list_h = (ui.available_height() - 48.0).max(120.0);
                    egui::ScrollArea::vertical()
                        .max_height(list_h)
                        .show(ui, |ui| {
                            let mut count = 0usize;
                            for app in &self.start_apps {
                                if !q.is_empty() && !app.name.to_lowercase().contains(&q) {
                                    continue;
                                }
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 28.0],
                                        egui::Button::new(format!("▸  {}", app.name)),
                                    )
                                    .clicked()
                                {
                                    launch_path = Some(app.path.clone());
                                    close_menu = true;
                                }
                                count += 1;
                                if count >= 80 {
                                    break;
                                }
                            }
                            if count == 0 {
                                ui.label(
                                    egui::RichText::new("No matching apps found")
                                        .color(GlassPalette::TEXT_MUTED),
                                );
                            }
                        });

                    // Footer Power Controls with two-step confirm for Restart / Shutdown
                    ui.separator();
                    ui.horizontal(|ui| {
                        if let Some(pending) = self.pending_power_confirm {
                            ui.label(
                                egui::RichText::new(format!("Confirm {}?", pending.label()))
                                    .color(GlassPalette::ACCENT_ROSE)
                                    .strong()
                                    .size(11.5),
                            );
                            if ui
                                .button(
                                    egui::RichText::new("Yes")
                                        .color(GlassPalette::ACCENT_ROSE)
                                        .strong(),
                                )
                                .clicked()
                            {
                                pending.execute();
                                self.pending_power_confirm = None;
                                close_menu = true;
                            }
                            if ui.button("Cancel").clicked() {
                                self.pending_power_confirm = None;
                            }
                        } else {
                            for act in [
                                PowerAction::Lock,
                                PowerAction::Sleep,
                                PowerAction::Restart,
                                PowerAction::Shutdown,
                            ] {
                                let label = act.label();
                                let text = if act.needs_confirm() {
                                    egui::RichText::new(label).size(11.0).color(GlassPalette::TEXT_SECONDARY)
                                } else {
                                    egui::RichText::new(label).size(11.0)
                                };
                                if ui.small_button(text).clicked() {
                                    if act.needs_confirm() {
                                        self.pending_power_confirm = Some(act);
                                    } else {
                                        act.execute();
                                        close_menu = true;
                                    }
                                }
                            }
                        }
                    });
                });
            });

        if let Some(p) = launch_path {
            let _ = open_item(&p);
        }
        if close_menu || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.start_menu_open = false;
            self.pending_power_confirm = None;
        }
        out
    }
}

impl Default for ShellDock {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "windows")]
fn local_time_hms_ymd() -> (u16, u16, u16, u16, u16, u16) {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    unsafe {
        let mut st: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut st);
        (st.wHour, st.wMinute, st.wSecond, st.wYear, st.wMonth, st.wDay)
    }
}

#[cfg(not(target_os = "windows"))]
fn local_time_hms_ymd() -> (u16, u16, u16, u16, u16, u16) {
    use std::time::SystemTime;
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let rem = secs % 86400;
    let h = (rem / 3600) as u16;
    let m = ((rem % 3600) / 60) as u16;
    let s = (rem % 60) as u16;
    (h, m, s, 2026, 1, 1)
}
