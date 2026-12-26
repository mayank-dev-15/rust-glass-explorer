//! Asynchronous text/code/image preview pane with spring fade-in and caching.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::SystemTime;

use egui::{Color32, ColorImage, CornerRadius, TextureHandle, TextureOptions, Vec2};

use crate::animations::Spring;
use crate::glass_theme::{draw_glass_panel, GlassPalette};

const MAX_TEXT_BYTES: usize = 48 * 1024;
const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum PreviewContent {
    None,
    Loading(PathBuf),
    Directory {
        name: String,
        child_count: usize,
        dir_count: usize,
        file_count: usize,
    },
    Text {
        ext: String,
        lines: Vec<String>,
        truncated: bool,
        byte_len: u64,
    },
    Image {
        width: usize,
        height: usize,
        rgba: Vec<u8>,
        byte_len: u64,
    },
    Binary {
        byte_len: u64,
        hex_head: String,
    },
    Archive {
        byte_len: u64,
        entry_count: usize,
        total_uncompressed: u64,
        comment: String,
        preview_items: Vec<(String, bool, u64, String)>,
    },
    Error(String),
}

struct LoadedPayload {
    path: PathBuf,
    content: PreviewContent,
}

pub struct PreviewPane {
    current_path: Option<PathBuf>,
    content: PreviewContent,
    texture: Option<TextureHandle>,
    rx: Option<Receiver<LoadedPayload>>,
    fade_spring: Spring,
}

impl PreviewPane {
    pub fn new() -> Self {
        Self {
            current_path: None,
            content: PreviewContent::None,
            texture: None,
            rx: None,
            fade_spring: Spring::smooth(0.0),
        }
    }

    /// Request preview for `path` (no-op if already loaded/loading for the same path).
    pub fn set_target(&mut self, path: Option<&Path>) {
        let next = path.map(Path::to_path_buf);
        if self.current_path == next {
            return;
        }
        self.current_path = next.clone();
        self.texture = None;
        self.fade_spring.snap(0.0);
        self.fade_spring.set_target(1.0);

        let Some(target) = next else {
            self.content = PreviewContent::None;
            self.rx = None;
            return;
        };

        self.content = PreviewContent::Loading(target.clone());
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);

        std::thread::spawn(move || {
            let content = load_preview_sync(&target);
            let _ = tx.send(LoadedPayload {
                path: target,
                content,
            });
        });
    }

    pub fn poll(&mut self, ctx: &egui::Context, dt: f32) -> bool {
        let mut animating = self.fade_spring.step(dt);

        if let Some(rx) = &self.rx {
            if let Ok(payload) = rx.try_recv() {
                if self.current_path.as_ref() == Some(&payload.path) {
                    if let PreviewContent::Image {
                        width,
                        height,
                        ref rgba,
                        ..
                    } = payload.content
                    {
                        let img = ColorImage::from_rgba_unmultiplied([width, height], rgba);
                        self.texture = Some(ctx.load_texture(
                            format!("preview:{}", payload.path.display()),
                            img,
                            TextureOptions::LINEAR,
                        ));
                    }
                    self.content = payload.content;
                    self.fade_spring.snap(0.15);
                    self.fade_spring.set_target(1.0);
                    animating = true;
                }
                self.rx = None;
            } else {
                // Keep repainting gently while background thread loads
                animating = true;
            }
        }

        animating
    }

    pub fn current_path(&self) -> Option<&Path> {
        self.current_path.as_deref()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_rect_before_wrap();
        draw_glass_panel(
            ui.painter(),
            avail,
            10,
            GlassPalette::PANEL_CARD,
            GlassPalette::RIM_SUBTLE,
            true,
        );

        let inner = avail.shrink(12.0);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            let Some(path) = &self.current_path else {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        egui::RichText::new("Select a file or folder to preview")
                            .color(GlassPalette::TEXT_MUTED)
                            .size(13.0),
                    );
                });
                return;
            };

            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());

            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(&file_name)
                        .strong()
                        .size(14.0)
                        .color(GlassPalette::TEXT_PRIMARY),
                );
            });
            ui.label(
                egui::RichText::new(path.display().to_string())
                    .size(10.5)
                    .color(GlassPalette::TEXT_MUTED),
            );
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            match &self.content {
                PreviewContent::None => {}
                PreviewContent::Loading(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("Loading preview...")
                                .color(GlassPalette::TEXT_SECONDARY),
                        );
                    });
                }
                PreviewContent::Directory {
                    child_count,
                    dir_count,
                    file_count,
                    ..
                } => {
                    ui.label(
                        egui::RichText::new(format!(
                            "Folder  •  {} items ({} folders, {} files)",
                            child_count, dir_count, file_count
                        ))
                        .color(GlassPalette::ACCENT_CYAN)
                        .size(12.5),
                    );
                    if let Ok(meta) = std::fs::metadata(path) {
                        if let Ok(mod_t) = meta.modified() {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(format!("Modified: {}", format_system_time(mod_t)))
                                    .color(GlassPalette::TEXT_SECONDARY)
                                    .size(11.5),
                            );
                        }
                    }
                }
                PreviewContent::Image {
                    width,
                    height,
                    byte_len,
                    ..
                } => {
                    ui.label(
                        egui::RichText::new(format!(
                            "Image  •  {} × {} px  •  {}",
                            width,
                            height,
                            format_bytes(*byte_len)
                        ))
                        .color(GlassPalette::ACCENT_EMERALD)
                        .size(11.5),
                    );
                    ui.add_space(8.0);
                    if let Some(tex) = &self.texture {
                        let max_w = ui.available_width().max(64.0);
                        let max_h = (ui.available_height() - 8.0).max(64.0);
                        let aspect = (*width as f32) / (*height as f32).max(1.0);
                        let mut draw_w = max_w;
                        let mut draw_h = draw_w / aspect.max(0.01);
                        if draw_h > max_h {
                            draw_h = max_h;
                            draw_w = draw_h * aspect;
                        }
                        let alpha = (self.fade_spring.value * 255.0).round().clamp(0.0, 255.0) as u8;
                        ui.centered_and_justified(|ui| {
                            ui.add(
                                egui::Image::new((tex.id(), Vec2::new(draw_w, draw_h)))
                                    .corner_radius(CornerRadius::same(8))
                                    .tint(Color32::from_rgba_unmultiplied(255, 255, 255, alpha)),
                            );
                        });
                    }
                }
                PreviewContent::Text {
                    ext,
                    lines,
                    truncated,
                    byte_len,
                } => {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}  •  {} lines  •  {}{}",
                            if ext.is_empty() { "TEXT" } else { ext.as_str() },
                            lines.len(),
                            format_bytes(*byte_len),
                            if *truncated { " (truncated)" } else { "" }
                        ))
                        .color(GlassPalette::ACCENT_INDIGO)
                        .size(11.5),
                    );
                    ui.add_space(6.0);
                    let is_code = matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "RS" | "TOML" | "JSON" | "JS" | "TS" | "PY" | "C" | "CPP" | "H" | "PS1" | "SH"
                    );
                    egui::ScrollArea::both()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (idx, line) in lines.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!("{:>4} ", idx + 1))
                                            .monospace()
                                            .size(11.5)
                                            .color(GlassPalette::TEXT_MUTED),
                                    );
                                    let color = if is_code {
                                        code_line_tint(line)
                                    } else {
                                        GlassPalette::TEXT_PRIMARY
                                    };
                                    ui.label(
                                        egui::RichText::new(line)
                                            .monospace()
                                            .size(12.0)
                                            .color(color),
                                    );
                                });
                            }
                        });
                }
                PreviewContent::Binary { byte_len, hex_head } => {
                    ui.label(
                        egui::RichText::new(format!("Binary File  •  {}", format_bytes(*byte_len)))
                            .color(GlassPalette::ACCENT_AMBER)
                            .size(12.0),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("Header (hex):")
                            .size(11.5)
                            .color(GlassPalette::TEXT_SECONDARY),
                    );
                    ui.label(
                        egui::RichText::new(hex_head)
                            .monospace()
                            .size(11.5)
                            .color(GlassPalette::TEXT_PRIMARY),
                    );
                }
                PreviewContent::Archive {
                    byte_len,
                    entry_count,
                    total_uncompressed,
                    comment,
                    preview_items,
                } => {
                    ui.label(
                        egui::RichText::new(format!(
                            "Archive  •  {} entries  •  {} → {} uncompressed",
                            entry_count,
                            format_bytes(*byte_len),
                            format_bytes(*total_uncompressed)
                        ))
                        .color(GlassPalette::ACCENT_INDIGO)
                        .size(12.0),
                    );
                    if !comment.is_empty() {
                        ui.label(
                            egui::RichText::new(comment)
                                .size(11.0)
                                .color(GlassPalette::TEXT_MUTED),
                        );
                    }
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (item_path, is_dir, size, method) in preview_items {
                                ui.horizontal(|ui| {
                                    let icon = if *is_dir { "📁" } else { "📄" };
                                    ui.label(
                                        egui::RichText::new(format!("{} {}", icon, item_path))
                                            .monospace()
                                            .size(11.5)
                                            .color(GlassPalette::TEXT_PRIMARY),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{}  {}",
                                                    format_bytes(*size),
                                                    method
                                                ))
                                                .monospace()
                                                .size(10.5)
                                                .color(GlassPalette::TEXT_MUTED),
                                            );
                                        },
                                    );
                                });
                            }
                            if *entry_count > preview_items.len() {
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "... and {} more entries (press Enter to browse inline)",
                                        entry_count - preview_items.len()
                                    ))
                                    .size(11.0)
                                    .color(GlassPalette::TEXT_MUTED),
                                );
                            }
                        });
                }
                PreviewContent::Error(err) => {
                    ui.label(
                        egui::RichText::new(format!("Preview unavailable: {}", err))
                            .color(GlassPalette::ACCENT_ROSE)
                            .size(12.0),
                    );
                }
            }
        });
    }

    /// Render a floating Quick Look (`Space`) modal preview over the active window.
    pub fn ui_quick_look(&mut self, ctx: &egui::Context, open: &mut bool) {
        if !*open {
            return;
        }
        let screen = ctx.screen_rect();
        let size = Vec2::new(
            (screen.width() * 0.68).clamp(480.0, 920.0),
            (screen.height() * 0.72).clamp(360.0, 680.0),
        );

        let title = self
            .current_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| format!("Quick Look — {}", n.to_string_lossy()))
            .unwrap_or_else(|| "Quick Look".to_string());

        // Dim backdrop behind Quick Look
        egui::Area::new(egui::Id::new("quick_look_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(4, 6, 12, 140),
                );
                if resp.clicked() {
                    *open = false;
                }
            });

        let mut close_clicked = false;
        let mut open_external = false;
        let path_for_open = self.current_path.clone();

        egui::Window::new(title)
            .id(egui::Id::new("quick_look_modal"))
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(size)
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                draw_glass_panel(
                    ui.painter(),
                    rect,
                    16,
                    Color32::from_rgba_unmultiplied(12, 16, 26, 240),
                    GlassPalette::ACCENT_CYAN,
                    true,
                );
                let inner = rect.shrink(14.0);
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Quick Look")
                                .strong()
                                .size(13.0)
                                .color(GlassPalette::ACCENT_CYAN),
                        );
                        ui.label(
                            egui::RichText::new("Space / Esc to close")
                                .size(11.0)
                                .color(GlassPalette::TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Close").clicked() {
                                close_clicked = true;
                            }
                            if path_for_open.is_some()
                                && ui.small_button("Open").clicked()
                            {
                                open_external = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    self.ui(ui);
                });
            });

        if open_external {
            if let Some(p) = path_for_open {
                let _ = crate::actions::open_item(&p);
            }
        }
        if close_clicked {
            *open = false;
        }
    }
}

impl Default for PreviewPane {
    fn default() -> Self {
        Self::new()
    }
}

fn code_line_tint(line: &str) -> Color32 {
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") || trimmed.starts_with('#') || trimmed.starts_with("--") {
        Color32::from_rgb(112, 134, 158)
    } else if trimmed.starts_with("fn ")
        || trimmed.starts_with("pub ")
        || trimmed.starts_with("struct ")
        || trimmed.starts_with("enum ")
        || trimmed.starts_with("impl ")
        || trimmed.starts_with("use ")
        || trimmed.starts_with("def ")
        || trimmed.starts_with("class ")
    {
        Color32::from_rgb(147, 197, 253)
    } else {
        GlassPalette::TEXT_PRIMARY
    }
}

fn load_preview_sync(path: &Path) -> PreviewContent {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return PreviewContent::Error(e.to_string()),
    };

    if meta.is_dir() {
        let mut child_count = 0usize;
        let mut dir_count = 0usize;
        let mut file_count = 0usize;
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten().take(1000) {
                child_count += 1;
                if entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false) {
                    dir_count += 1;
                } else {
                    file_count += 1;
                }
            }
        }
        return PreviewContent::Directory {
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            child_count,
            dir_count,
            file_count,
        };
    }

    let byte_len = meta.len();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_uppercase())
        .unwrap_or_default();

    if crate::archive::is_archive_path(path) {
        if let Ok(info) = crate::archive::list_archive(path) {
            let preview_items = info
                .entries
                .iter()
                .take(120)
                .map(|e| {
                    (
                        e.path.clone(),
                        e.is_dir,
                        e.uncompressed_size,
                        crate::archive::compression_method_label(e.method).to_string(),
                    )
                })
                .collect();
            return PreviewContent::Archive {
                byte_len,
                entry_count: info.entries.len(),
                total_uncompressed: info.total_uncompressed,
                comment: info.comment,
                preview_items,
            };
        }
    }

    let is_image = matches!(
        ext.as_str(),
        "PNG" | "JPG" | "JPEG" | "GIF" | "WEBP" | "BMP" | "ICO"
    );
    if is_image && byte_len <= MAX_IMAGE_BYTES {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(img) = image::load_from_memory(&bytes) {
                let rgba_img = img.to_rgba8();
                let (w, h) = rgba_img.dimensions();
                return PreviewContent::Image {
                    width: w as usize,
                    height: h as usize,
                    rgba: rgba_img.into_raw(),
                    byte_len,
                };
            }
        }
    }

    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) => return PreviewContent::Error(e.to_string()),
    };
    let mut buf = vec![0u8; MAX_TEXT_BYTES.min(byte_len as usize)];
    let n = file.read(&mut buf).unwrap_or(0);
    buf.truncate(n);

    // Heuristic: treat as text if valid UTF-8 and no NUL bytes in prefix
    let has_nul = buf.iter().take(1024).any(|&b| b == 0);
    if !has_nul {
        if let Ok(text) = std::str::from_utf8(&buf) {
            let lines = text
                .lines()
                .take(400)
                .map(|l| l.replace('\t', "    "))
                .collect();
            return PreviewContent::Text {
                ext,
                lines,
                truncated: byte_len as usize > n,
                byte_len,
            };
        }
    }

    let mut hex_head = String::new();
    for (row_idx, chunk) in buf.iter().take(64).copied().collect::<Vec<u8>>().chunks(8).enumerate() {
        if row_idx > 0 {
            hex_head.push('\n');
        }
        hex_head.push_str(&format!("{:04X}: ", row_idx * 8));
        for (i, b) in chunk.iter().enumerate() {
            if i > 0 {
                hex_head.push(' ');
            }
            hex_head.push_str(&format!("{:02X}", b));
        }
    }

    PreviewContent::Binary { byte_len, hex_head }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

pub fn format_system_time(t: SystemTime) -> String {
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86400;
    let rem = secs % 86400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    // Civil date from Unix days (Howard Hinnant algorithm)
    let z = days as i64 + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = y + if mo <= 2 { 1 } else { 0 };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", yr, mo, d, h, m)
}
