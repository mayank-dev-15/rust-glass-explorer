//! Toggleable Standalone Glass Shell Dock with live clock, pinned apps, and Desktop mode.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Color32, Pos2, Rect, Sense, Vec2};

use crate::actions::open_item;
use crate::animations::Spring;
use crate::glass_theme::{draw_glass_panel, draw_glow_pill, GlassPalette};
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
pub enum DockOutput {
    None,
    OpenExplorer,
    ToggleDesktopMode,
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
    last_win_refresh: Instant,
}

impl ShellDock {
    pub fn new() -> Self {
        let apps = vec![
            DockApp::new(
                "explorer",
                "Files",
                "📁",
                GlassPalette::ACCENT_CYAN,
                "__internal_explorer__",
                vec![],
            ),
            DockApp::new(
                "terminal",
                "Terminal",
                ">_",
                GlassPalette::ACCENT_EMERALD,
                "powershell.exe",
                vec!["-NoExit".into()],
            ),
            DockApp::new(
                "notepad",
                "Notepad",
                "📝",
                GlassPalette::ACCENT_INDIGO,
                "notepad.exe",
                vec![],
            ),
            DockApp::new(
                "calc",
                "Calc",
                "∑",
                GlassPalette::ACCENT_AMBER,
                "calc.exe",
                vec![],
            ),
            DockApp::new(
                "taskmgr",
                "Tasks",
                "⚡",
                GlassPalette::ACCENT_ROSE,
                "taskmgr.exe",
                vec![],
            ),
            DockApp::new(
                "settings",
                "Settings",
                "⚙",
                Color32::from_rgb(167, 139, 250),
                "ms-settings:",
                vec![],
            ),
        ];

        Self {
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
            last_win_refresh: Instant::now() - Duration::from_secs(2),
        }
    }

    pub fn step(&mut self, dt: f32) -> bool {
        self.refresh_clock();
        if self.last_win_refresh.elapsed() >= Duration::from_millis(650) {
            self.last_win_refresh = Instant::now();
            self.running_windows = enumerate_running_windows("Rust-Glass Explorer");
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

    /// Launch a dock app by index.
    pub fn launch_app(&self, idx: usize) {
        let Some(app) = self.apps.get(idx) else {
            return;
        };
        if app.command == "__internal_explorer__" {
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

    /// Render the compact floating glass dock bar (used both at bottom of Explorer and in Standalone Dock mode).
    pub fn ui_dock_bar(&mut self, ui: &mut egui::Ui, is_standalone: bool) -> DockOutput {
        let mut out = DockOutput::None;
        let bar_h = if is_standalone { 62.0 } else { 50.0 };
        let avail = ui.available_rect_before_wrap();
        let bar_w = (avail.width() - 24.0).clamp(360.0, 1180.0);
        let bar_rect = Rect::from_center_size(
            Pos2::new(avail.center().x, avail.min.y + bar_h * 0.5 + 4.0),
            Vec2::new(bar_w, bar_h),
        );

        draw_glass_panel(
            ui.painter(),
            bar_rect,
            16,
            Color32::from_rgba_unmultiplied(12, 16, 26, 210),
            GlassPalette::RIM_LIGHT,
            true,
        );

        let inner = bar_rect.shrink2(Vec2::new(14.0, 6.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.horizontal_centered(|ui| {
                // Start Menu Glass Button
                let start_btn = ui
                    .selectable_label(
                        self.start_menu_open,
                        egui::RichText::new("❖ Start")
                            .strong()
                            .size(12.5)
                            .color(GlassPalette::ACCENT_CYAN),
                    )
                    .on_hover_text("Start Menu Apps");
                if start_btn.clicked() {
                    self.start_menu_open = !self.start_menu_open;
                }

                ui.separator();

                // Live Clock pill
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(&self.last_clock_str)
                            .monospace()
                            .strong()
                            .size(if is_standalone { 16.0 } else { 14.0 })
                            .color(GlassPalette::TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(&self.last_date_str)
                            .size(9.5)
                            .color(GlassPalette::TEXT_MUTED),
                    );
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);

                // Pinned apps with spring magnification
                for (idx, app) in self.apps.iter_mut().enumerate() {
                    let base_size = if is_standalone { 40.0 } else { 34.0 };
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(base_size + 6.0, base_size), Sense::click());
                    let hovered = resp.hovered();
                    app.scale_spring.set_target(if hovered { 1.24 } else { 1.0 });
                    let s = app.scale_spring.value;
                    let lift = (s - 1.0) * 14.0;
                    let icon_rect = Rect::from_center_size(
                        Pos2::new(rect.center().x, rect.center().y - lift),
                        Vec2::splat(base_size * s),
                    );

                    if hovered {
                        draw_glow_pill(ui.painter(), icon_rect, app.accent, 0.9);
                    } else {
                        draw_glass_panel(
                            ui.painter(),
                            icon_rect,
                            10,
                            Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                            GlassPalette::RIM_SUBTLE,
                            false,
                        );
                    }

                    ui.painter().text(
                        icon_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        &app.glyph,
                        egui::FontId::proportional(15.0 * s),
                        if hovered {
                            Color32::WHITE
                        } else {
                            app.accent
                        },
                    );

                    let clicked = resp.on_hover_text(&app.label).clicked();
                    if clicked {
                        if app.command == "__internal_explorer__" {
                            out = DockOutput::OpenExplorer;
                        } else {
                            out = DockOutput::LaunchApp(idx);
                        }
                    }
                }

                // Live Running Windows Taskbar (EnumWindows)
                if !self.running_windows.is_empty() {
                    ui.separator();
                    let max_wins = ((bar_w - 480.0).max(120.0) / 118.0) as usize;
                    for win in self.running_windows.iter().take(max_wins.max(1).min(6)) {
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

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let desktop_btn = ui.selectable_label(
                        self.desktop_mode,
                        egui::RichText::new(if self.desktop_mode {
                            "🖥 Desktop On"
                        } else {
                            "🖥 Desktop"
                        })
                        .size(11.5),
                    );
                    if desktop_btn.clicked() {
                        out = DockOutput::ToggleDesktopMode;
                    }

                    if is_standalone {
                        if ui
                            .button(egui::RichText::new("⤢ Explorer").size(11.5))
                            .clicked()
                        {
                            out = DockOutput::OpenExplorer;
                        }
                    }
                });
            });
        });

        out
    }

    /// Render the full Standalone Glass Shell / Desktop overlay mode.
    pub fn ui_desktop_shell(&mut self, ui: &mut egui::Ui) -> DockOutput {
        let mut out = DockOutput::None;
        let avail = ui.available_rect_before_wrap();

        // Ambient clock hero in center-top
        let hero_rect = Rect::from_center_size(
            Pos2::new(avail.center().x, avail.min.y + 100.0),
            Vec2::new(360.0, 120.0),
        );
        draw_glass_panel(
            ui.painter(),
            hero_rect,
            18,
            Color32::from_rgba_unmultiplied(12, 16, 26, 170),
            GlassPalette::RIM_LIGHT,
            true,
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(hero_rect.shrink(14.0)), |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(&self.last_clock_str)
                        .monospace()
                        .strong()
                        .size(44.0)
                        .color(GlassPalette::TEXT_PRIMARY),
                );
                ui.label(
                    egui::RichText::new(format!("{}  •  Rust-Glass Desktop Shell", self.last_date_str))
                        .size(12.5)
                        .color(GlassPalette::ACCENT_CYAN),
                );
            });
        });

        // Pinned folders grid in middle
        if !self.pinned_folders.is_empty() {
            let grid_rect = Rect::from_center_size(
                Pos2::new(avail.center().x, avail.center().y),
                Vec2::new((avail.width() - 80.0).min(680.0), 180.0),
            );
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(grid_rect), |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (idx, (name, path)) in self.pinned_folders.iter().enumerate() {
                        let btn = ui.add_sized(
                            [150.0, 56.0],
                            egui::Button::new(format!("📂 {}", name))
                                .fill(Color32::from_rgba_unmultiplied(20, 26, 40, 180)),
                        );
                        if btn.on_hover_text(path.display().to_string()).clicked() {
                            out = DockOutput::OpenPinnedPath(idx);
                        }
                    }
                });
            });
        }

        // Bottom dock bar
        let dock_area = Rect::from_min_max(
            Pos2::new(avail.min.x, avail.max.y - 78.0),
            avail.max,
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(dock_area), |ui| {
            let dock_out = self.ui_dock_bar(ui, true);
            if dock_out != DockOutput::None {
                out = dock_out;
            }
        });

        out
    }

    pub fn ui_start_menu_overlay(&mut self, ctx: &egui::Context) {
        if !self.start_menu_open {
            return;
        }
        let mut launch_path: Option<PathBuf> = None;
        let mut close_menu = false;

        egui::Window::new("❖ Start Menu")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::LEFT_BOTTOM, Vec2::new(16.0, -76.0))
            .fixed_size(Vec2::new(360.0, 420.0))
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                draw_glass_panel(
                    ui.painter(),
                    rect,
                    16,
                    Color32::from_rgba_unmultiplied(12, 16, 26, 232),
                    GlassPalette::RIM_LIGHT,
                    true,
                );
                let inner = rect.shrink(12.0);
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Start Apps")
                                .strong()
                                .color(GlassPalette::ACCENT_CYAN),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("✕").clicked() {
                                close_menu = true;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.start_query)
                            .hint_text("Search installed Windows apps...")
                            .desired_width(f32::INFINITY),
                    );
                    resp.request_focus();
                    ui.add_space(6.0);
                    let q = self.start_query.trim().to_lowercase();
                    egui::ScrollArea::vertical().show(ui, |ui| {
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
                            if count >= 60 {
                                break;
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
        }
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
