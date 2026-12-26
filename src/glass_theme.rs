//! WinRust-inspired clean matte obsidian design system + optional DWM backdrop.
//! Loads native Windows `Segoe UI` and `Consolas` fonts for razor-sharp typography.

use std::sync::Arc;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlassStyle {
    ObsidianAcrylic,
    MicaDark,
    TabbedMica,
    FrostedSlate,
}

impl GlassStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::ObsidianAcrylic => "Matte Dark",
            Self::MicaDark => "Mica Dark",
            Self::TabbedMica => "Tabbed Mica",
            Self::FrostedSlate => "Obsidian Glass",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::ObsidianAcrylic => Self::MicaDark,
            Self::MicaDark => Self::TabbedMica,
            Self::TabbedMica => Self::FrostedSlate,
            Self::FrostedSlate => Self::ObsidianAcrylic,
        }
    }

    pub fn backdrop_type(self) -> i32 {
        match self {
            Self::ObsidianAcrylic => 2, // Mica subtle (clean, no muddy wash)
            Self::MicaDark => 2,
            Self::TabbedMica => 4,
            Self::FrostedSlate => 3, // Acrylic
        }
    }
}

/// Clean WinRust matte dark palette (no garish neon bubbles or washed-out gradients).
pub struct GlassPalette;

impl GlassPalette {
    pub const BG_BASE: Color32 = Color32::from_rgb(20, 20, 22);         // #141416 main canvas
    pub const BG_SIDEBAR: Color32 = Color32::from_rgb(24, 24, 27);      // #18181B sidebar
    pub const BG_CHROME: Color32 = Color32::from_rgb(27, 27, 31);       // #1B1B1F toolbar/tabs
    pub const PANEL_DARK: Color32 = Color32::from_rgb(24, 24, 27);      // #18181B
    pub const PANEL_CARD: Color32 = Color32::from_rgb(31, 31, 36);      // #1F1F24 cards
    pub const PANEL_ELEVATED: Color32 = Color32::from_rgb(36, 36, 42);  // #24242A popovers

    pub const ROW_HOVER: Color32 = Color32::from_rgb(34, 34, 39);         // clean subtle hover
    pub const ROW_SELECTED: Color32 = Color32::from_rgb(30, 44, 68);      // crisp calm blue-slate selection

    pub const RIM_LIGHT: Color32 = Color32::from_rgb(48, 48, 56);         // subtle 1px border (no invalid premul alpha!)
    pub const RIM_SUBTLE: Color32 = Color32::from_rgb(36, 36, 42);        // subtle hairline border
    pub const DIVIDER: Color32 = Color32::from_rgb(39, 39, 44);           // #27272C hairline

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 238, 242); // #ECEEF2
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(168, 174, 186);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(112, 118, 130);

    pub const ACCENT_CYAN: Color32 = Color32::from_rgb(59, 130, 246);   // Clean WinRust blue
    pub const ACCENT_BLUE: Color32 = Color32::from_rgb(59, 130, 246);
    pub const ACCENT_INDIGO: Color32 = Color32::from_rgb(129, 140, 248);
    pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(139, 92, 246);
    pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(34, 197, 94);
    pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
    pub const ACCENT_ROSE: Color32 = Color32::from_rgb(239, 68, 68);
}

/// Loads native Windows `Segoe UI` and `Consolas` fonts for crisp native Windows rendering.
pub fn load_windows_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert("segoe_ui".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe_ui".to_owned());
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts.font_data.insert("consolas".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "consolas".to_owned());
    }

    ctx.set_fonts(fonts);
}

/// Configures `egui` visuals to match clean native WinRust dark styling.
pub fn apply_egui_glass_style(ctx: &egui::Context, _style: GlassStyle) {
    load_windows_fonts(ctx);

    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.panel_fill = GlassPalette::BG_BASE;
    visuals.window_fill = GlassPalette::PANEL_ELEVATED;
    visuals.extreme_bg_color = Color32::from_rgb(16, 16, 18);
    visuals.faint_bg_color = Color32::from_rgb(26, 26, 30);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0_f32, GlassPalette::DIVIDER);

    visuals.widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, GlassPalette::TEXT_SECONDARY);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, GlassPalette::DIVIDER);

    visuals.widgets.inactive.bg_fill = Color32::from_rgb(35, 35, 40);
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, GlassPalette::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(46, 46, 53);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 16);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 22));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);

    visuals.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(59, 130, 246, 42);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, GlassPalette::ACCENT_BLUE);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);

    visuals.selection.bg_fill = GlassPalette::ROW_SELECTED;
    visuals.selection.stroke = Stroke::new(1.0_f32, GlassPalette::ACCENT_BLUE);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(6.0_f32, 4.0_f32);
    style.spacing.button_padding = Vec2::new(9.0_f32, 4.0_f32);
    style.spacing.scroll.bar_width = 7.0_f32;
    style.spacing.scroll.floating = true;
    style.visuals = visuals;
    ctx.set_style(style);
}

pub fn draw_soft_shadow(painter: &egui::Painter, rect: Rect, rounding: f32, elevation: f32) {
    let e = elevation.clamp(0.0_f32, 1.5_f32);
    if e <= 0.01_f32 {
        return;
    }
    let sh = rect.expand(4.0_f32 * e).translate(Vec2::new(0.0_f32, 3.0_f32 * e));
    painter.rect_filled(
        sh,
        CornerRadius::same((rounding + 4.0_f32 * e).round().clamp(0.0_f32, 255.0_f32) as u8),
        Color32::from_rgba_unmultiplied(0, 0, 0, (48.0_f32 * e).round() as u8),
    );
}

pub fn draw_curved_specular(painter: &egui::Painter, rect: Rect, _rounding: f32, intensity: f32) {
    // Crisp 1px top highlight instead of muddy white gradient wash
    let a = (intensity * 45.0_f32).round().clamp(0.0_f32, 255.0_f32) as u8;
    painter.line_segment(
        [Pos2::new(rect.min.x + 8.0_f32, rect.min.y + 0.5_f32), Pos2::new(rect.max.x - 8.0_f32, rect.min.y + 0.5_f32)],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, a)),
    );
}

pub fn draw_liquid_glass_panel(
    painter: &egui::Painter,
    rect: Rect,
    rounding: u8,
    fill: Color32,
    border: Color32,
    _accent_tint: Color32,
    elevation: f32,
) {
    if rect.width() < 2.0_f32 || rect.height() < 2.0_f32 {
        return;
    }
    if elevation > 0.05_f32 {
        draw_soft_shadow(painter, rect, rounding as f32, elevation);
    }
    let cr = CornerRadius::same(rounding);
    painter.rect_filled(rect, cr, fill);
    painter.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
}

pub fn draw_liquid_pill(
    painter: &egui::Painter,
    rect: Rect,
    fill: Color32,
    _accent: Color32,
    rim_alpha: u8,
    shadow_strength: f32,
) {
    if rect.width() < 4.0_f32 || rect.height() < 4.0_f32 {
        return;
    }
    let r = (rect.height() * 0.5_f32).round().clamp(2.0_f32, 32.0_f32) as u8;
    draw_soft_shadow(painter, rect, r as f32, shadow_strength);
    let cr = CornerRadius::same(r);
    painter.rect_filled(rect, cr, fill);
    painter.rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, rim_alpha.min(36))),
        StrokeKind::Inside,
    );
}

pub fn draw_glass_panel(
    painter: &egui::Painter,
    rect: Rect,
    rounding: u8,
    fill: Color32,
    border: Color32,
    _specular: bool,
) {
    let cr = CornerRadius::same(rounding);
    painter.rect_filled(rect, cr, fill);
    painter.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
}

/// Clean WinRust flat selected row highlight with crisp 2px left accent bar.
pub fn draw_glow_pill(painter: &egui::Painter, rect: Rect, accent: Color32, intensity: f32) {
    if rect.width() < 4.0_f32 || rect.height() < 4.0_f32 {
        return;
    }
    let cr = CornerRadius::same(4);
    let a = (intensity * 32.0_f32).round().clamp(8.0_f32, 48.0_f32) as u8;
    painter.rect_filled(
        rect,
        cr,
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), a),
    );
    let bar = Rect::from_min_max(
        Pos2::new(rect.min.x + 1.0_f32, rect.min.y + 4.0_f32),
        Pos2::new(rect.min.x + 3.0_f32, rect.max.y - 4.0_f32),
    );
    painter.rect_filled(bar, CornerRadius::same(1), accent);
}

pub fn draw_storage_bar(painter: &egui::Painter, rect: Rect, _fraction: f32, animated_fraction: f32) {
    let f = animated_fraction.clamp(0.0_f32, 1.0_f32);
    let r = CornerRadius::same((rect.height() * 0.5_f32).round().max(1.0_f32) as u8);
    painter.rect_filled(rect, r, Color32::from_rgb(48, 48, 54));
    let fill_col = if f > 0.90_f32 {
        GlassPalette::ACCENT_ROSE
    } else if f > 0.78_f32 {
        GlassPalette::ACCENT_AMBER
    } else {
        GlassPalette::ACCENT_BLUE
    };
    if f > 0.01_f32 {
        let fill_w = (rect.width() * f).max(rect.height());
        let fill = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        painter.rect_filled(fill, r, fill_col);
    }
}

pub fn draw_sparkline(
    painter: &egui::Painter,
    rect: Rect,
    samples: &[f32],
    max_value: f32,
    color: Color32,
    fill_alpha: u8,
    show_dot: bool,
) {
    if rect.width() < 4.0_f32 || rect.height() < 4.0_f32 {
        return;
    }
    let clipped = painter.with_clip_rect(rect);
    let max_v = max_value.max(1.0_f32);

    // Subtle Task Manager style grid lines (horizontal + vertical)
    let grid_col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 26);
    for i in 1..4 {
        let y = rect.min.y + rect.height() * (i as f32 / 4.0_f32);
        clipped.line_segment([Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y)], Stroke::new(1.0_f32, grid_col));
    }
    for i in 1..6 {
        let x = rect.min.x + rect.width() * (i as f32 / 6.0_f32);
        clipped.line_segment([Pos2::new(x, rect.min.y), Pos2::new(x, rect.max.y)], Stroke::new(1.0_f32, grid_col));
    }

    if samples.len() < 2 {
        return;
    }
    let n = samples.len();
    let step_x = rect.width() / (n - 1) as f32;
    let mut line_pts = Vec::with_capacity(n);
    for (i, &v) in samples.iter().enumerate() {
        let norm = (v / max_v).clamp(0.0_f32, 1.0_f32);
        let x = rect.min.x + i as f32 * step_x;
        let y = rect.max.y - norm * (rect.height() - 2.0_f32) - 1.0_f32;
        line_pts.push(Pos2::new(x, y));
    }

    if fill_alpha > 0 {
        let mut mesh = egui::Mesh::default();
        let top_c = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), fill_alpha);
        let bot_c = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (fill_alpha / 5).max(4));
        for p in &line_pts {
            let ti = mesh.vertices.len() as u32;
            mesh.colored_vertex(*p, top_c);
            mesh.colored_vertex(Pos2::new(p.x, rect.max.y), bot_c);
            if ti >= 2 {
                mesh.add_triangle(ti - 2, ti - 1, ti);
                mesh.add_triangle(ti - 1, ti + 1, ti);
            }
        }
        clipped.add(Shape::mesh(mesh));
    }

    clipped.add(Shape::line(line_pts.clone(), Stroke::new(1.5_f32, color)));
    if show_dot {
        if let Some(&last) = line_pts.last() {
            clipped.circle_filled(last, 2.5_f32, color);
        }
    }
}

pub fn draw_ring_gauge(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    thickness: f32,
    ratio: f32,
    color: Color32,
    track_color: Color32,
) {
    let r = ratio.clamp(0.0_f32, 1.0_f32);
    painter.circle_stroke(center, radius, Stroke::new(thickness, track_color));
    if r <= 0.005_f32 {
        return;
    }
    let segs = ((r * 36.0_f32).ceil() as usize).max(2);
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = r * std::f32::consts::TAU;
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let a = start + sweep * (i as f32 / segs as f32);
        pts.push(Pos2::new(center.x + a.cos() * radius, center.y + a.sin() * radius));
    }
    painter.add(Shape::line(pts, Stroke::new(thickness, color)));
}

pub fn draw_micro_bar(painter: &egui::Painter, rect: Rect, ratio: f32, color: Color32) {
    let r = ratio.clamp(0.0_f32, 1.0_f32);
    let cr = CornerRadius::same(2);
    painter.rect_filled(rect, cr, Color32::from_rgb(52, 52, 58));
    if r > 0.02_f32 {
        let h = (rect.height() * r).max(2.0_f32);
        let fill = Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - h), rect.max);
        painter.rect_filled(fill, cr, color);
    }
}

pub fn draw_battery_glyph(painter: &egui::Painter, rect: Rect, percent: Option<u8>, charging: bool) {
    let body = Rect::from_min_max(rect.min, Pos2::new(rect.max.x - 3.0_f32, rect.max.y));
    let cap = Rect::from_center_size(
        Pos2::new(rect.max.x - 1.5_f32, rect.center().y),
        Vec2::new(2.0_f32, (rect.height() * 0.45_f32).max(4.0_f32)),
    );
    let stroke_c = GlassPalette::TEXT_SECONDARY;
    painter.rect_stroke(body, CornerRadius::same(2), Stroke::new(1.0_f32, stroke_c), StrokeKind::Inside);
    painter.rect_filled(cap, CornerRadius::same(1), stroke_c);

    let pct = percent.unwrap_or(100).min(100);
    let col = if charging {
        GlassPalette::ACCENT_EMERALD
    } else if pct <= 18 {
        GlassPalette::ACCENT_ROSE
    } else if pct <= 35 {
        GlassPalette::ACCENT_AMBER
    } else {
        GlassPalette::TEXT_PRIMARY
    };
    let inner = body.shrink(2.0_f32);
    let w = (inner.width() * (pct as f32 / 100.0_f32)).max(1.5_f32);
    painter.rect_filled(Rect::from_min_size(inner.min, Vec2::new(w, inner.height())), CornerRadius::same(1), col);
}

pub fn draw_frosted_backdrop(painter: &egui::Painter, rect: Rect, darkness: u8, _accent: Color32) {
    painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(16, 16, 20, darkness));
}

pub fn metric_color(percent: f32, normal_color: Color32) -> Color32 {
    if percent >= 85.0_f32 {
        GlassPalette::ACCENT_ROSE
    } else if percent >= 65.0_f32 {
        GlassPalette::ACCENT_AMBER
    } else {
        normal_color
    }
}

#[cfg(target_os = "windows")]
pub fn apply_win32_dwm_glass(frame: &eframe::Frame, style: GlassStyle, borderless: bool) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION, WS_THICKFRAME,
    };

    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = win32.hwnd.get() as HWND;

    unsafe {
        // Immersive dark mode + exact WinRust dark titlebar color (#1B1B1F)
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &dark as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );
        // COLORREF is 0x00BBGGRR
        let caption: u32 = 0x001F_1B1B;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR as u32,
            &caption as *const _ as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        let text_col: u32 = 0x00F2_EEEC;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TEXT_COLOR as u32,
            &text_col as *const _ as *const _,
            std::mem::size_of::<u32>() as u32,
        );

        let corner: i32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );

        const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
        let backdrop = style.backdrop_type();
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );

        let mut ws = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        if borderless {
            ws &= !(WS_CAPTION | WS_THICKFRAME);
        } else {
            ws |= WS_CAPTION | WS_THICKFRAME;
        }
        SetWindowLongW(hwnd, GWL_STYLE, ws as i32);
        SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_win32_dwm_glass(_frame: &eframe::Frame, _style: GlassStyle, _borderless: bool) {}
