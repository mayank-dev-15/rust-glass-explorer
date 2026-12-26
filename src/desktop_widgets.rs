//! MacDesk-inspired Liquid Glass Desktop Widgets, `%USERPROFILE%\Desktop` icon grid,
//! and full-screen frosted Launchpad app launcher with staggered spring reveal.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::animations::{ease_out_back, stagger_progress, Spring};
use crate::dynamic_island::IslandTelemetry;
use crate::fs_engine::{format_bytes, DriveInfo};
use crate::glass_theme::{
    draw_frosted_backdrop, draw_glow_pill, draw_liquid_glass_panel, draw_ring_gauge,
    draw_sparkline, draw_storage_bar, metric_color, GlassPalette,
};

/// A file or folder icon displayed on the Desktop surface.
#[derive(Debug, Clone)]
pub struct DesktopIcon {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub ext: String,
}

/// An app entry shown inside the full-screen frosted Launchpad.
#[derive(Debug, Clone)]
pub struct LaunchpadEntry {
    pub name: String,
    pub path: PathBuf,
    pub category_hint: String,
    pub accent: Color32,
}

/// Convert `win_shell::StartMenuApp` entries into styled Launchpad tiles.
pub fn entries_from_start_menu(apps: &[crate::win_shell::StartMenuApp]) -> Vec<LaunchpadEntry> {
    const PALETTE: [Color32; 6] = [
        GlassPalette::ACCENT_CYAN,
        GlassPalette::ACCENT_INDIGO,
        GlassPalette::ACCENT_VIOLET,
        GlassPalette::ACCENT_EMERALD,
        GlassPalette::ACCENT_AMBER,
        GlassPalette::ACCENT_ROSE,
    ];
    apps.iter()
        .map(|app| {
            let hash = app
                .name
                .bytes()
                .fold(0_usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
            let lower = app.name.to_lowercase();
            let category_hint = if lower.contains("term")
                || lower.contains("shell")
                || lower.contains("cmd")
                || lower.contains("code")
                || lower.contains("git")
            {
                "Dev"
            } else if lower.contains("setting") || lower.contains("control") || lower.contains("admin") {
                "System"
            } else if lower.contains("media") || lower.contains("music") || lower.contains("photo") {
                "Media"
            } else {
                "App"
            };
            LaunchpadEntry {
                name: app.name.clone(),
                path: app.path.clone(),
                category_hint: category_hint.to_string(),
                accent: PALETTE[hash % PALETTE.len()],
            }
        })
        .collect()
}

/// Events emitted by Desktop Widgets or the Launchpad overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesktopWidgetOutput {
    None,
    OpenPath(PathBuf),
    OpenInExplorer(PathBuf),
    LaunchApp(PathBuf),
    OpenTasks,
    OpenCleaner,
    OpenLaunchpad,
    CloseLaunchpad,
    RefreshDesktopIcons,
}

/// Stateful controller for MacDesk Desktop Widgets, Desktop icon grid, and Launchpad.
pub struct DesktopWidgets {
    pub show_clock_widget: bool,
    pub show_telemetry_widget: bool,
    pub show_storage_widget: bool,
    pub show_notes_widget: bool,
    pub show_desktop_icons: bool,
    pub quick_notes: String,
    pub desktop_icons: Vec<DesktopIcon>,
    pub launchpad_query: String,
    pub launchpad_spring: Spring,
    pub selected_icon: Option<usize>,
    pub notes_dirty: bool,
    notes_path: PathBuf,
    notes_save_timer: f32,
    notes_saved_flash: f32,
    icon_hover_springs: Vec<Spring>,
    launchpad_hover_springs: Vec<Spring>,
    launchpad_elapsed: f32,
    launchpad_was_open: bool,
    last_icon_refresh: Instant,
    elapsed: f32,
}

impl DesktopWidgets {
    pub fn new() -> Self {
        let notes_path = Self::notes_file_path();
        let mut s = Self {
            show_clock_widget: true,
            show_telemetry_widget: true,
            show_storage_widget: true,
            show_notes_widget: true,
            show_desktop_icons: true,
            quick_notes: String::new(),
            desktop_icons: Vec::new(),
            launchpad_query: String::new(),
            launchpad_spring: Spring::soft(1.0_f32),
            selected_icon: None,
            notes_dirty: false,
            notes_path,
            notes_save_timer: 0.0_f32,
            notes_saved_flash: 0.0_f32,
            icon_hover_springs: Vec::new(),
            launchpad_hover_springs: Vec::new(),
            launchpad_elapsed: 0.0_f32,
            launchpad_was_open: false,
            last_icon_refresh: Instant::now() - Duration::from_secs(120),
            elapsed: 0.0_f32,
        };
        s.load_notes();
        s.refresh_desktop_icons();
        s
    }

    /// Persistent path: `%APPDATA%\rust-glass-explorer\quick_notes.txt`.
    pub fn notes_file_path() -> PathBuf {
        if let Ok(appdata) = std::env::var("APPDATA") {
            PathBuf::from(appdata)
                .join("rust-glass-explorer")
                .join("quick_notes.txt")
        } else {
            PathBuf::from("rust-glass-explorer-notes.txt")
        }
    }

    /// Load persisted quick notes from disk.
    pub fn load_notes(&mut self) {
        if let Ok(text) = std::fs::read_to_string(&self.notes_path) {
            self.quick_notes = text;
            self.notes_dirty = false;
        }
    }

    /// Save quick notes immediately to disk.
    pub fn save_notes(&self) -> Result<(), String> {
        Self::save_notes_to(&self.notes_path, &self.quick_notes)
    }

    fn save_notes_to(path: &Path, content: &str) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create notes dir: {e}"))?;
            }
        }
        std::fs::write(path, content).map_err(|e| format!("Failed to save notes: {e}"))
    }

    /// Scan `%USERPROFILE%\Desktop` into `self.desktop_icons`.
    pub fn refresh_desktop_icons(&mut self) {
        self.last_icon_refresh = Instant::now();
        let mut icons = Vec::new();
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let desktop = PathBuf::from(profile).join("Desktop");
            if let Ok(rd) = std::fs::read_dir(desktop) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.eq_ignore_ascii_case("desktop.ini") {
                        continue;
                    }
                    let is_dir = path.is_dir();
                    let ext = if is_dir {
                        String::new()
                    } else {
                        path.extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("")
                            .to_lowercase()
                    };
                    icons.push(DesktopIcon {
                        name,
                        path,
                        is_dir,
                        ext,
                    });
                }
            }
        }
        icons.sort_by(|a, b| match (a.is_dir, b.is_dir) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        });
        self.icon_hover_springs.resize(icons.len(), Spring::bouncy(1.0_f32));
        self.desktop_icons = icons;
    }

    /// Trigger the staggered spring reveal when entering or leaving Launchpad.
    pub fn set_launchpad_open(&mut self, open: bool) {
        self.launchpad_spring.set_target(if open { 1.0_f32 } else { 0.0_f32 });
        if open && !self.launchpad_was_open {
            self.launchpad_spring.snap(0.0_f32);
            self.launchpad_spring.set_target(1.0_f32);
            self.launchpad_elapsed = 0.0_f32;
        }
        self.launchpad_was_open = open;
    }

    /// Advance hover/reveal springs and handle debounced auto-save for quick notes.
    pub fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.0_f32, 0.08_f32);
        let mut active = false;
        self.elapsed += dt;

        if self.launchpad_was_open {
            if self.launchpad_elapsed < 2.2_f32 {
                self.launchpad_elapsed += dt;
                active = true;
            }
        }

        active |= self.launchpad_spring.step(dt);

        for s in &mut self.icon_hover_springs {
            active |= s.step(dt);
        }
        for s in &mut self.launchpad_hover_springs {
            active |= s.step(dt);
        }

        if self.notes_dirty {
            self.notes_save_timer -= dt;
            active = true;
            if self.notes_save_timer <= 0.0_f32 {
                if self.save_notes().is_ok() {
                    self.notes_dirty = false;
                    self.notes_saved_flash = 1.6_f32;
                } else {
                    self.notes_save_timer = 2.0_f32;
                }
            }
        }
        if self.notes_saved_flash > 0.0_f32 {
            self.notes_saved_flash = (self.notes_saved_flash - dt).max(0.0_f32);
            active = true;
        }

        active
    }

    /// Render the MacDesk Desktop surface: `%USERPROFILE%\Desktop` icon grid on the left
    /// and a stack of Liquid Glass widgets on the right.
    pub fn ui_desktop_surface(
        &mut self,
        ui: &mut egui::Ui,
        telemetry: &IslandTelemetry<'_>,
        drives: &[DriveInfo],
    ) -> DesktopWidgetOutput {
        let mut out = DesktopWidgetOutput::None;
        if self.last_icon_refresh.elapsed() >= Duration::from_secs(30) {
            self.refresh_desktop_icons();
        }

        let avail = ui.available_rect_before_wrap();
        let pad = 16.0_f32;
        let widgets_visible = self.show_clock_widget
            || self.show_telemetry_widget
            || self.show_storage_widget
            || self.show_notes_widget;
        let widget_col_w = if widgets_visible {
            (avail.width() * 0.28_f32).clamp(278.0_f32, 336.0_f32)
        } else {
            0.0_f32
        };

        // Right column: Liquid Glass Widget Stack
        if widgets_visible {
            let w_rect = Rect::from_min_max(
                Pos2::new(avail.max.x - widget_col_w - pad, avail.min.y + pad),
                Pos2::new(avail.max.x - pad, avail.max.y - pad),
            );
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(w_rect), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("desktop_widgets_scroll")
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if self.show_clock_widget {
                            self.render_clock_widget(ui, telemetry);
                            ui.add_space(10.0_f32);
                        }
                        if self.show_telemetry_widget {
                            if self.render_telemetry_widget(ui, telemetry) {
                                out = DesktopWidgetOutput::OpenTasks;
                            }
                            ui.add_space(10.0_f32);
                        }
                        if self.show_storage_widget && !drives.is_empty() {
                            let st_out = self.render_storage_widget(ui, drives);
                            if st_out != DesktopWidgetOutput::None {
                                out = st_out;
                            }
                            ui.add_space(10.0_f32);
                        }
                        if self.show_notes_widget {
                            self.render_notes_widget(ui);
                        }
                    });
            });
        }

        // Left/Main area: `%USERPROFILE%\Desktop` icon grid
        if self.show_desktop_icons {
            let icon_max_x = if widgets_visible {
                avail.max.x - widget_col_w - pad * 2.0_f32
            } else {
                avail.max.x - pad
            };
            let icons_rect = Rect::from_min_max(
                Pos2::new(avail.min.x + pad, avail.min.y + pad),
                Pos2::new(icon_max_x.max(avail.min.x + 120.0_f32), avail.max.y - pad),
            );
            let icon_out = self.render_desktop_icons(ui, icons_rect);
            if icon_out != DesktopWidgetOutput::None {
                out = icon_out;
            }
        }

        out
    }

    fn render_clock_widget(&self, ui: &mut egui::Ui, telemetry: &IslandTelemetry<'_>) {
        let w = ui.available_width();
        let h = 114.0_f32;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());

        draw_liquid_glass_panel(
            ui.painter(),
            rect,
            18,
            Color32::from_rgba_unmultiplied(10, 14, 24, 194),
            GlassPalette::RIM_LIGHT,
            GlassPalette::ACCENT_CYAN,
            0.75_f32,
        );

        let secs_norm = parse_seconds(telemetry.clock_text) / 60.0_f32;
        let ring_center = Pos2::new(rect.max.x - 42.0_f32, rect.center().y);
        draw_ring_gauge(
            ui.painter(),
            ring_center,
            24.0_f32,
            3.5_f32,
            secs_norm,
            GlassPalette::ACCENT_CYAN,
            Color32::from_rgba_unmultiplied(255, 255, 255, 20),
        );
        ui.painter().text(
            ring_center,
            Align2::CENTER_CENTER,
            format!("{:02}", (secs_norm * 60.0_f32).round() as u32 % 60),
            FontId::monospace(11.5_f32),
            GlassPalette::TEXT_PRIMARY,
        );

        let greeting = greeting_for_clock(telemetry.clock_text);
        ui.painter().text(
            Pos2::new(rect.min.x + 18.0_f32, rect.min.y + 24.0_f32),
            Align2::LEFT_CENTER,
            greeting,
            FontId::proportional(11.0_f32),
            GlassPalette::ACCENT_CYAN,
        );

        let short_time = if telemetry.clock_text.len() >= 5 {
            &telemetry.clock_text[..5]
        } else {
            telemetry.clock_text
        };
        ui.painter().text(
            Pos2::new(rect.min.x + 18.0_f32, rect.min.y + 58.0_f32),
            Align2::LEFT_CENTER,
            short_time,
            FontId::monospace(38.0_f32),
            GlassPalette::TEXT_PRIMARY,
        );

        ui.painter().text(
            Pos2::new(rect.min.x + 18.0_f32, rect.min.y + 92.0_f32),
            Align2::LEFT_CENTER,
            telemetry.date_text,
            FontId::proportional(12.0_f32),
            GlassPalette::TEXT_SECONDARY,
        );
    }

    fn render_telemetry_widget(&self, ui: &mut egui::Ui, telemetry: &IslandTelemetry<'_>) -> bool {
        let w = ui.available_width();
        let h = 148.0_f32;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());

        let border = if resp.hovered() {
            Color32::from_rgba_unmultiplied(125, 211, 252, 95)
        } else {
            GlassPalette::RIM_LIGHT
        };
        draw_liquid_glass_panel(
            ui.painter(),
            rect,
            18,
            Color32::from_rgba_unmultiplied(10, 14, 24, 194),
            border,
            GlassPalette::ACCENT_INDIGO,
            0.7_f32,
        );

        let painter = ui.painter();
        painter.text(
            Pos2::new(rect.min.x + 16.0_f32, rect.min.y + 18.0_f32),
            Align2::LEFT_CENTER,
            "LIVE TELEMETRY",
            FontId::proportional(10.0_f32),
            GlassPalette::TEXT_MUTED,
        );
        painter.text(
            Pos2::new(rect.max.x - 16.0_f32, rect.min.y + 18.0_f32),
            Align2::RIGHT_CENTER,
            format!("{} procs  ▸", telemetry.process_count),
            FontId::proportional(10.0_f32),
            GlassPalette::ACCENT_CYAN,
        );

        let cpu_color = metric_color(telemetry.cpu_percent, GlassPalette::ACCENT_CYAN);
        let ram_color = metric_color(telemetry.ram_percent, GlassPalette::ACCENT_INDIGO);

        // CPU row
        let cpu_label_y = rect.min.y + 42.0_f32;
        painter.text(
            Pos2::new(rect.min.x + 16.0_f32, cpu_label_y),
            Align2::LEFT_CENTER,
            format!("CPU  {:4.1}%", telemetry.cpu_percent),
            FontId::monospace(11.5_f32),
            cpu_color,
        );
        let cpu_spark = Rect::from_min_max(
            Pos2::new(rect.min.x + 16.0_f32, rect.min.y + 52.0_f32),
            Pos2::new(rect.max.x - 16.0_f32, rect.min.y + 84.0_f32),
        );
        draw_sparkline(painter, cpu_spark, telemetry.cpu_history, 100.0_f32, cpu_color, 64, true);

        // RAM row
        let ram_label_y = rect.min.y + 98.0_f32;
        painter.text(
            Pos2::new(rect.min.x + 16.0_f32, ram_label_y),
            Align2::LEFT_CENTER,
            format!(
                "RAM  {:4.1}%   {:.1}/{:.1} GB",
                telemetry.ram_percent, telemetry.ram_used_gb, telemetry.ram_total_gb
            ),
            FontId::monospace(10.5_f32),
            ram_color,
        );
        let ram_spark = Rect::from_min_max(
            Pos2::new(rect.min.x + 16.0_f32, rect.min.y + 108.0_f32),
            Pos2::new(rect.max.x - 16.0_f32, rect.min.y + 138.0_f32),
        );
        draw_sparkline(painter, ram_spark, telemetry.ram_history, 100.0_f32, ram_color, 54, true);

        resp.on_hover_text("Open Task Manager (Ctrl+2)").clicked()
    }

    fn render_storage_widget(&self, ui: &mut egui::Ui, drives: &[DriveInfo]) -> DesktopWidgetOutput {
        let mut out = DesktopWidgetOutput::None;
        let shown = drives.len().min(4);
        let w = ui.available_width();
        let h = 44.0_f32 + shown as f32 * 38.0_f32;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());

        draw_liquid_glass_panel(
            ui.painter(),
            rect,
            18,
            Color32::from_rgba_unmultiplied(10, 14, 24, 194),
            GlassPalette::RIM_LIGHT,
            GlassPalette::ACCENT_EMERALD,
            0.65_f32,
        );

        let inner = rect.shrink2(Vec2::new(15.0_f32, 11.0_f32));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("STORAGE")
                        .size(10.0_f32)
                        .color(GlassPalette::TEXT_MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button(
                            egui::RichText::new("Clean ▸")
                                .size(10.0_f32)
                                .color(GlassPalette::ACCENT_CYAN),
                        )
                        .clicked()
                    {
                        out = DesktopWidgetOutput::OpenCleaner;
                    }
                });
            });
            ui.add_space(4.0_f32);

            for drive in drives.iter().take(4) {
                let ratio = drive.used_fraction();
                let (row_rect, row_resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0_f32), Sense::click());
                if row_resp.hovered() {
                    ui.painter().rect_filled(
                        row_rect.expand2(Vec2::new(4.0_f32, 1.0_f32)),
                        egui::CornerRadius::same(7),
                        Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                    );
                }
                ui.painter().text(
                    Pos2::new(row_rect.min.x, row_rect.min.y + 8.0_f32),
                    Align2::LEFT_CENTER,
                    drive.display_name(),
                    FontId::proportional(11.5_f32),
                    GlassPalette::TEXT_PRIMARY,
                );
                ui.painter().text(
                    Pos2::new(row_rect.max.x, row_rect.min.y + 8.0_f32),
                    Align2::RIGHT_CENTER,
                    format!("{} free", format_bytes(drive.free_bytes)),
                    FontId::monospace(10.0_f32),
                    GlassPalette::TEXT_SECONDARY,
                );
                let bar_rect = Rect::from_min_max(
                    Pos2::new(row_rect.min.x, row_rect.min.y + 19.0_f32),
                    Pos2::new(row_rect.max.x, row_rect.min.y + 26.0_f32),
                );
                draw_storage_bar(ui.painter(), bar_rect, ratio, ratio);
                if row_resp.clicked() {
                    out = DesktopWidgetOutput::OpenInExplorer(drive.root.clone());
                }
                ui.add_space(3.0_f32);
            }
        });

        out
    }

    fn render_notes_widget(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        let h = 152.0_f32;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());

        draw_liquid_glass_panel(
            ui.painter(),
            rect,
            18,
            Color32::from_rgba_unmultiplied(10, 14, 24, 194),
            GlassPalette::RIM_LIGHT,
            GlassPalette::ACCENT_AMBER,
            0.65_f32,
        );

        let inner = rect.shrink2(Vec2::new(14.0_f32, 10.0_f32));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("QUICK NOTES")
                        .size(10.0_f32)
                        .color(GlassPalette::TEXT_MUTED),
                );
                if self.notes_dirty {
                    ui.label(
                        egui::RichText::new("• saving")
                            .size(9.5_f32)
                            .color(GlassPalette::ACCENT_AMBER),
                    );
                } else if self.notes_saved_flash > 0.0_f32 {
                    ui.label(
                        egui::RichText::new("• saved")
                            .size(9.5_f32)
                            .color(GlassPalette::ACCENT_EMERALD),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !self.quick_notes.is_empty() && ui.small_button("Clear").clicked() {
                        self.quick_notes.clear();
                        self.notes_dirty = true;
                        self.notes_save_timer = 0.25_f32;
                    }
                });
            });
            ui.add_space(4.0_f32);

            let resp = ui.add_sized(
                Vec2::new(ui.available_width(), (ui.available_height() - 2.0_f32).max(60.0_f32)),
                egui::TextEdit::multiline(&mut self.quick_notes)
                    .hint_text("Jot down a thought, command, or reminder...")
                    .frame(false)
                    .font(egui::FontId::proportional(12.0_f32)),
            );
            if resp.changed() {
                self.notes_dirty = true;
                self.notes_save_timer = 0.65_f32;
            }
        });
    }

    fn render_desktop_icons(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
    ) -> DesktopWidgetOutput {
        let mut out = DesktopWidgetOutput::None;
        let tile_w = 88.0_f32;
        let tile_h = 92.0_f32;
        let gap = 10.0_f32;
        let cols = (((rect.width() + gap) / (tile_w + gap)).floor() as usize).max(1);

        if self.icon_hover_springs.len() < self.desktop_icons.len() {
            self.icon_hover_springs
                .resize(self.desktop_icons.len(), Spring::bouncy(1.0_f32));
        }

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
            // Subtle header strip with Refresh + Launchpad trigger
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("DESKTOP")
                        .size(10.0_f32)
                        .color(GlassPalette::TEXT_MUTED),
                );
                if ui.small_button("↻").on_hover_text("Refresh Desktop icons").clicked() {
                    self.refresh_desktop_icons();
                    out = DesktopWidgetOutput::RefreshDesktopIcons;
                }
                if ui
                    .small_button(
                        egui::RichText::new("⊞ Launchpad")
                            .size(10.5_f32)
                            .color(GlassPalette::ACCENT_CYAN),
                    )
                    .clicked()
                {
                    out = DesktopWidgetOutput::OpenLaunchpad;
                }
            });
            ui.add_space(8.0_f32);

            egui::ScrollArea::vertical()
                .id_salt("desktop_icons_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let count = self.desktop_icons.len();
                    let rows = (count + cols - 1) / cols;
                    for r in 0..rows {
                        ui.horizontal(|ui| {
                            for c in 0..cols {
                                let idx = r * cols + c;
                                if idx >= count {
                                    break;
                                }
                                let (t_rect, t_resp) =
                                    ui.allocate_exact_size(Vec2::new(tile_w, tile_h), Sense::click());
                                let hovered = t_resp.hovered();
                                let selected = self.selected_icon == Some(idx);
                                self.icon_hover_springs[idx]
                                    .set_target(if hovered { 1.08_f32 } else { 1.0_f32 });
                                let scale = self.icon_hover_springs[idx].value;

                                if selected {
                                    draw_glow_pill(ui.painter(), t_rect, GlassPalette::ACCENT_CYAN, 0.72_f32);
                                } else if hovered {
                                    ui.painter().rect_filled(
                                        t_rect,
                                        egui::CornerRadius::same(12),
                                        Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                                    );
                                    ui.painter().rect_stroke(
                                        t_rect,
                                        egui::CornerRadius::same(12),
                                        Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
                                        StrokeKind::Inside,
                                    );
                                }

                                let icon = &self.desktop_icons[idx];
                                let (badge_glyph, badge_color) = desktop_icon_style(icon);
                                let badge_rect = Rect::from_center_size(
                                    Pos2::new(t_rect.center().x, t_rect.min.y + 30.0_f32),
                                    Vec2::splat(42.0_f32 * scale),
                                );
                                draw_liquid_glass_panel(
                                    ui.painter(),
                                    badge_rect,
                                    12,
                                    Color32::from_rgba_unmultiplied(
                                        badge_color.r(),
                                        badge_color.g(),
                                        badge_color.b(),
                                        if hovered { 54 } else { 36 },
                                    ),
                                    Color32::from_rgba_unmultiplied(
                                        badge_color.r(),
                                        badge_color.g(),
                                        badge_color.b(),
                                        if hovered { 150 } else { 90 },
                                    ),
                                    badge_color,
                                    if hovered { 0.7_f32 } else { 0.3_f32 },
                                );
                                ui.painter().text(
                                    badge_rect.center(),
                                    Align2::CENTER_CENTER,
                                    badge_glyph,
                                    FontId::proportional(17.0_f32 * scale),
                                    Color32::WHITE,
                                );

                                let display_name = truncate_label(&icon.name, 14);
                                ui.painter().text(
                                    Pos2::new(t_rect.center().x, t_rect.max.y - 20.0_f32),
                                    Align2::CENTER_CENTER,
                                    display_name,
                                    FontId::proportional(11.0_f32),
                                    GlassPalette::TEXT_PRIMARY,
                                );

                                if t_resp.clicked() {
                                    self.selected_icon = Some(idx);
                                }
                                if t_resp.double_clicked() {
                                    out = if icon.is_dir {
                                        DesktopWidgetOutput::OpenInExplorer(icon.path.clone())
                                    } else {
                                        DesktopWidgetOutput::OpenPath(icon.path.clone())
                                    };
                                }
                                let path_clone = icon.path.clone();
                                let is_dir = icon.is_dir;
                                t_resp.context_menu(|ui| {
                                    if ui.button("Open").clicked() {
                                        out = if is_dir {
                                            DesktopWidgetOutput::OpenInExplorer(path_clone.clone())
                                        } else {
                                            DesktopWidgetOutput::OpenPath(path_clone.clone())
                                        };
                                        ui.close_menu();
                                    }
                                    if ui.button("Reveal in Files").clicked() {
                                        let parent = path_clone
                                            .parent()
                                            .map(Path::to_path_buf)
                                            .unwrap_or_else(|| path_clone.clone());
                                        out = DesktopWidgetOutput::OpenInExplorer(parent);
                                        ui.close_menu();
                                    }
                                    ui.separator();
                                    if ui.button("Refresh Desktop").clicked() {
                                        self.refresh_desktop_icons();
                                        out = DesktopWidgetOutput::RefreshDesktopIcons;
                                        ui.close_menu();
                                    }
                                });
                                ui.add_space(gap - 6.0_f32);
                            }
                        });
                        ui.add_space(gap);
                    }
                });
        });

        out
    }

    /// Render the full-screen frosted **Launchpad** searchable app launcher grid with spring reveal.
    pub fn ui_launchpad_overlay(
        &mut self,
        ui: &mut egui::Ui,
        apps: &[LaunchpadEntry],
    ) -> DesktopWidgetOutput {
        let mut out = DesktopWidgetOutput::None;
        let avail = ui.available_rect_before_wrap();
        let reveal = self.launchpad_spring.value.clamp(0.0_f32, 1.0_f32);
        let darkness = (188.0_f32 * reveal).round() as u8;
        draw_frosted_backdrop(ui.painter(), avail, darkness, GlassPalette::ACCENT_CYAN);

        // Top-centered frosted search capsule
        let search_w = (avail.width() - 80.0_f32).clamp(280.0_f32, 460.0_f32);
        let search_rect = Rect::from_center_size(
            Pos2::new(avail.center().x, avail.min.y + 48.0_f32),
            Vec2::new(search_w, 42.0_f32),
        );
        draw_liquid_glass_panel(
            ui.painter(),
            search_rect,
            21,
            Color32::from_rgba_unmultiplied(15, 21, 34, 218),
            Color32::from_rgba_unmultiplied(180, 215, 255, 48),
            GlassPalette::ACCENT_CYAN,
            1.0_f32,
        );
        let mut enter_pressed = false;
        ui.allocate_new_ui(
            egui::UiBuilder::new().max_rect(search_rect.shrink2(Vec2::new(16.0_f32, 8.0_f32))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    let (sr, _) = ui.allocate_exact_size(Vec2::splat(16.0_f32), Sense::hover());
                    crate::icons::draw_icon(ui.painter(), sr, crate::icons::Icon::Search, GlassPalette::ACCENT_BLUE);
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.launchpad_query)
                            .hint_text("Search installed apps...")
                            .frame(false)
                            .desired_width(search_w - 118.0_f32)
                            .font(egui::FontId::proportional(14.0_f32)),
                    );
                    if !self.launchpad_query.is_empty() && crate::icons::icon_button(ui, crate::icons::Icon::Close, 20.0_f32, false, "Clear").clicked() {
                        self.launchpad_query.clear();
                    }
                    if ui.small_button("Esc").on_hover_text("Close Launchpad").clicked() {
                        out = DesktopWidgetOutput::CloseLaunchpad;
                    }
                    enter_pressed =
                        edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if !edit.has_focus() && self.launchpad_elapsed < 0.2_f32 {
                        edit.request_focus();
                    }
                });
            },
        );

        let q = self.launchpad_query.trim().to_lowercase();
        let filtered: Vec<&LaunchpadEntry> = apps
            .iter()
            .filter(|a| {
                q.is_empty()
                    || a.name.to_lowercase().contains(&q)
                    || a.category_hint.to_lowercase().contains(&q)
            })
            .collect();

        if enter_pressed {
            if let Some(first) = filtered.first() {
                return DesktopWidgetOutput::LaunchApp(first.path.clone());
            }
        }

        if self.launchpad_hover_springs.len() < filtered.len() {
            self.launchpad_hover_springs
                .resize(filtered.len(), Spring::bouncy(1.0_f32));
        }

        // Responsive squircle grid
        let grid_rect = Rect::from_min_max(
            Pos2::new(avail.min.x + 36.0_f32, avail.min.y + 92.0_f32),
            Pos2::new(avail.max.x - 36.0_f32, avail.max.y - 24.0_f32),
        );
        let tile_w = 114.0_f32;
        let tile_h = 108.0_f32;
        let gap = 14.0_f32;
        let cols = (((grid_rect.width() + gap) / (tile_w + gap)).floor() as usize).max(2);

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(grid_rect), |ui| {
            if filtered.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(60.0_f32);
                    ui.label(
                        egui::RichText::new("No matching apps found")
                            .size(15.0_f32)
                            .color(GlassPalette::TEXT_SECONDARY),
                    );
                });
                return;
            }

            egui::ScrollArea::vertical()
                .id_salt("launchpad_grid_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let count = filtered.len();
                    let rows = (count + cols - 1) / cols;
                    for r in 0..rows {
                        ui.horizontal(|ui| {
                            let row_items = (count - r * cols).min(cols);
                            let row_w = row_items as f32 * tile_w + (row_items.saturating_sub(1)) as f32 * gap;
                            let lead = ((ui.available_width() - row_w) * 0.5_f32).max(0.0_f32);
                            if lead > 1.0_f32 {
                                ui.add_space(lead);
                            }
                            for c in 0..row_items {
                                let idx = r * cols + c;
                                let entry = filtered[idx];
                                let (t_rect, t_resp) =
                                    ui.allocate_exact_size(Vec2::new(tile_w, tile_h), Sense::click());
                                let hovered = t_resp.hovered();
                                self.launchpad_hover_springs[idx]
                                    .set_target(if hovered { 1.12_f32 } else { 1.0_f32 });
                                let hover_scale = self.launchpad_hover_springs[idx].value;

                                // Staggered spring reveal entrance
                                let p = stagger_progress(self.launchpad_elapsed, idx, 0.018_f32, 0.28_f32);
                                let enter_scale = 0.72_f32 + 0.28_f32 * ease_out_back(p);
                                let y_shift = (1.0_f32 - p) * 18.0_f32;
                                let total_scale = hover_scale * enter_scale * (0.85_f32 + 0.15_f32 * reveal);
                                let alpha_mul = (p * reveal).clamp(0.0_f32, 1.0_f32);

                                if hovered {
                                    ui.painter().rect_filled(
                                        t_rect,
                                        egui::CornerRadius::same(16),
                                        Color32::from_rgba_unmultiplied(
                                            entry.accent.r(),
                                            entry.accent.g(),
                                            entry.accent.b(),
                                            (22.0_f32 * alpha_mul) as u8,
                                        ),
                                    );
                                }

                                let sq_size = 56.0_f32 * total_scale;
                                let sq_rect = Rect::from_center_size(
                                    Pos2::new(t_rect.center().x, t_rect.min.y + 38.0_f32 + y_shift),
                                    Vec2::splat(sq_size),
                                );
                                draw_liquid_glass_panel(
                                    ui.painter(),
                                    sq_rect,
                                    16,
                                    Color32::from_rgba_unmultiplied(
                                        entry.accent.r(),
                                        entry.accent.g(),
                                        entry.accent.b(),
                                        ((if hovered { 78.0_f32 } else { 46.0_f32 }) * alpha_mul) as u8,
                                    ),
                                    Color32::from_rgba_unmultiplied(
                                        entry.accent.r(),
                                        entry.accent.g(),
                                        entry.accent.b(),
                                        ((if hovered { 185.0_f32 } else { 112.0_f32 }) * alpha_mul) as u8,
                                    ),
                                    entry.accent,
                                    if hovered { 1.05_f32 } else { 0.55_f32 } * alpha_mul,
                                );

                                let mono = monogram(&entry.name);
                                ui.painter().text(
                                    sq_rect.center(),
                                    Align2::CENTER_CENTER,
                                    mono,
                                    FontId::proportional(20.0_f32 * total_scale),
                                    Color32::from_rgba_unmultiplied(255, 255, 255, (255.0_f32 * alpha_mul) as u8),
                                );

                                let label = truncate_label(&entry.name, 16);
                                ui.painter().text(
                                    Pos2::new(t_rect.center().x, t_rect.max.y - 22.0_f32 + y_shift),
                                    Align2::CENTER_CENTER,
                                    label,
                                    FontId::proportional(11.5_f32),
                                    Color32::from_rgba_unmultiplied(238, 242, 249, (240.0_f32 * alpha_mul) as u8),
                                );

                                ui.painter().text(
                                    Pos2::new(t_rect.center().x, t_rect.max.y - 9.0_f32 + y_shift),
                                    Align2::CENTER_CENTER,
                                    &entry.category_hint,
                                    FontId::proportional(9.0_f32),
                                    Color32::from_rgba_unmultiplied(156, 168, 190, (170.0_f32 * alpha_mul) as u8),
                                );

                                let t_resp = t_resp.on_hover_text(&entry.name);
                                if t_resp.clicked() {
                                    out = DesktopWidgetOutput::LaunchApp(entry.path.clone());
                                }
                                let p_clone = entry.path.clone();
                                t_resp.context_menu(|ui| {
                                    if ui.button("Launch").clicked() {
                                        out = DesktopWidgetOutput::LaunchApp(p_clone.clone());
                                        ui.close_menu();
                                    }
                                    if ui.button("Open Containing Folder").clicked() {
                                        let parent = p_clone
                                            .parent()
                                            .map(Path::to_path_buf)
                                            .unwrap_or_else(|| p_clone.clone());
                                        out = DesktopWidgetOutput::OpenInExplorer(parent);
                                        ui.close_menu();
                                    }
                                });

                                if c + 1 < row_items {
                                    ui.add_space(gap - 6.0_f32);
                                }
                            }
                        });
                        ui.add_space(gap);
                    }
                });
        });

        out
    }
}

impl Default for DesktopWidgets {
    fn default() -> Self {
        Self::new()
    }
}

fn desktop_icon_style(icon: &DesktopIcon) -> (&'static str, Color32) {
    if icon.is_dir {
        return ("📁", GlassPalette::ACCENT_CYAN);
    }
    match icon.ext.as_str() {
        "lnk" | "url" => ("↗", GlassPalette::ACCENT_VIOLET),
        "exe" | "msi" | "bat" | "ps1" => ("⚡", GlassPalette::ACCENT_EMERALD),
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "svg" => ("▣", GlassPalette::ACCENT_ROSE),
        "zip" | "7z" | "rar" | "tar" | "gz" | "apk" | "jar" => ("◫", GlassPalette::ACCENT_AMBER),
        "rs" | "py" | "js" | "ts" | "toml" | "json" | "md" | "txt" => ("‹›", GlassPalette::ACCENT_INDIGO),
        _ => ("▪", GlassPalette::TEXT_SECONDARY),
    }
}

fn monogram(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().filter(|w| !w.is_empty()).collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('A');
        let b = words[1].chars().next().unwrap_or('p');
        format!("{}{}", a.to_uppercase(), b.to_uppercase())
    } else {
        let alnum: String = name.chars().filter(|c| c.is_alphanumeric()).take(2).collect();
        alnum.to_uppercase()
    }
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() && max_chars > 1 {
        let trimmed: String = head.chars().take(max_chars - 1).collect();
        format!("{trimmed}…")
    } else {
        head
    }
}

fn parse_seconds(clock: &str) -> f32 {
    clock
        .split(':')
        .nth(2)
        .and_then(|s| s.trim().parse::<f32>().ok())
        .unwrap_or(0.0_f32)
        .clamp(0.0_f32, 59.0_f32)
}

fn greeting_for_clock(clock: &str) -> &'static str {
    let hour = clock
        .split(':')
        .next()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(12);
    match hour {
        5..=11 => "Good Morning",
        12..=17 => "Good Afternoon",
        18..=21 => "Good Evening",
        _ => "Night Mode",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_save_and_load_roundtrip() {
        let tmp = std::env::temp_dir().join("rust_glass_quick_notes_test.txt");
        let _ = std::fs::remove_file(&tmp);
        let sample = "Check disk usage\nRun cargo build --release";
        DesktopWidgets::save_notes_to(&tmp, sample).expect("save notes");
        let loaded = std::fs::read_to_string(&tmp).expect("read notes");
        assert_eq!(loaded, sample);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn monogram_and_greeting() {
        assert_eq!(monogram("Visual Studio Code"), "VS");
        assert_eq!(monogram("Notepad"), "NO");
        assert_eq!(greeting_for_clock("09:15:00"), "Good Morning");
        assert_eq!(greeting_for_clock("23:10:05"), "Night Mode");
        assert!((parse_seconds("12:34:45") - 45.0_f32).abs() < 0.01_f32);
    }
}
