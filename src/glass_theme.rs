//! Rust-Glass dark obsidian/acrylic visual design system & Win32 DWM backdrop controller.

use egui::{Color32, CornerRadius, Margin, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

/// Supported Win32 DWM glass backdrop styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlassStyle {
    /// Deep obsidian acrylic (`DWMSBT_TRANSIENTWINDOW` = 3)
    ObsidianAcrylic,
    /// Windows 11 Mica dark (`DWMSBT_MAINWINDOW` = 2)
    MicaDark,
    /// Tabbed Mica (`DWMSBT_TABBEDWINDOW` = 4)
    TabbedMica,
    /// Pure software dark glass fallback
    FrostedSlate,
}

impl GlassStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::ObsidianAcrylic => "Obsidian Acrylic",
            Self::MicaDark => "Mica Dark",
            Self::TabbedMica => "Tabbed Mica",
            Self::FrostedSlate => "Frosted Slate",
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
}

/// Core Rust-Glass palette constants.
pub struct GlassPalette;

impl GlassPalette {
    pub const BG_BASE: Color32 = Color32::from_rgba_premultiplied(8, 10, 16, 175);
    pub const PANEL_DARK: Color32 = Color32::from_rgba_premultiplied(13, 17, 26, 185);
    pub const PANEL_ELEVATED: Color32 = Color32::from_rgba_premultiplied(20, 26, 38, 205);
    pub const PANEL_CARD: Color32 = Color32::from_rgba_premultiplied(24, 30, 44, 155);
    pub const RIM_LIGHT: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 26);
    pub const RIM_SUBTLE: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 14);
    pub const ACCENT_CYAN: Color32 = Color32::from_rgb(56, 189, 248);
    pub const ACCENT_INDIGO: Color32 = Color32::from_rgb(129, 140, 248);
    pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(52, 211, 153);
    pub const ACCENT_AMBER: Color32 = Color32::from_rgb(251, 191, 36);
    pub const ACCENT_ROSE: Color32 = Color32::from_rgb(251, 113, 133);
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(238, 242, 249);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(156, 168, 190);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(96, 108, 130);
}

/// Applies transparent dark visuals to `egui::Context` so Win32 DWM glass shows through.
pub fn apply_egui_glass_style(ctx: &egui::Context, style_mode: GlassStyle) {
    let mut visuals = egui::Visuals::dark();
    let base_alpha = match style_mode {
        GlassStyle::ObsidianAcrylic => 140,
        GlassStyle::MicaDark => 155,
        GlassStyle::TabbedMica => 150,
        GlassStyle::FrostedSlate => 225,
    };
    visuals.panel_fill = Color32::from_rgba_unmultiplied(9, 12, 18, base_alpha);
    visuals.window_fill = Color32::from_rgba_unmultiplied(14, 18, 28, 225);
    visuals.extreme_bg_color = Color32::from_rgba_unmultiplied(6, 8, 13, 200);
    visuals.faint_bg_color = Color32::from_rgba_unmultiplied(255, 255, 255, 8);
    visuals.window_stroke = Stroke::new(1.0, GlassPalette::RIM_LIGHT);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);

    visuals.widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, GlassPalette::TEXT_SECONDARY);
    visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 10);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 8);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, GlassPalette::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 32);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 24);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(56, 189, 248, 95));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, GlassPalette::TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 52);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, GlassPalette::ACCENT_CYAN);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 55);
    visuals.selection.stroke = Stroke::new(1.0, GlassPalette::ACCENT_CYAN);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(6.0, 4.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.window_margin = Margin::same(10);
    ctx.set_style(style);
}

/// Draw a translucent glass panel with a crisp top specular rim highlight.
pub fn draw_glass_panel(
    painter: &Painter,
    rect: Rect,
    rounding: u8,
    fill: Color32,
    border: Color32,
    top_specular: bool,
) {
    let cr = CornerRadius::same(rounding);
    painter.rect_filled(rect, cr, fill);
    painter.rect_stroke(rect, cr, Stroke::new(1.0, border), StrokeKind::Inside);

    if top_specular && rect.width() > 16.0 {
        let inset = (rounding as f32).max(6.0);
        let y = rect.min.y + 1.0;
        let x0 = rect.min.x + inset;
        let x1 = rect.max.x - inset;
        if x1 > x0 {
            painter.line_segment(
                [Pos2::new(x0, y), Pos2::new(x1, y)],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 38)),
            );
        }
    }
}

/// Draw a glowing, spring-animated selection or active-tab pill.
pub fn draw_glow_pill(painter: &Painter, rect: Rect, accent: Color32, intensity: f32) {
    if rect.width() < 2.0 || rect.height() < 2.0 || intensity <= 0.01 {
        return;
    }
    let alpha_fill = (34.0 * intensity).round().clamp(0.0, 255.0) as u8;
    let alpha_stroke = (120.0 * intensity).round().clamp(0.0, 255.0) as u8;
    let alpha_glow = (18.0 * intensity).round().clamp(0.0, 255.0) as u8;

    let glow_rect = rect.expand(2.0);
    painter.rect_filled(
        glow_rect,
        CornerRadius::same(10),
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), alpha_glow),
    );
    painter.rect_filled(
        rect,
        CornerRadius::same(8),
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), alpha_fill),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), alpha_stroke),
        ),
        StrokeKind::Inside,
    );
}

/// Draw an animated drive storage usage bar with threshold color coding.
pub fn draw_storage_bar(painter: &Painter, rect: Rect, used_ratio: f32, animated_ratio: f32) {
    let ratio = animated_ratio.clamp(0.0, 1.0);
    let cr = CornerRadius::same((rect.height() * 0.5).round() as u8);
    painter.rect_filled(rect, cr, Color32::from_rgba_unmultiplied(255, 255, 255, 16));

    if ratio > 0.005 {
        let bar_color = if used_ratio >= 0.90 {
            GlassPalette::ACCENT_ROSE
        } else if used_ratio >= 0.75 {
            GlassPalette::ACCENT_AMBER
        } else {
            GlassPalette::ACCENT_CYAN
        };
        let fill_w = (rect.width() * ratio).max(rect.height());
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w.min(rect.width()), rect.height()));
        painter.rect_filled(fill_rect, cr, bar_color);

        // Specular highlight along top of progress bar
        let hi_rect = Rect::from_min_size(
            fill_rect.min,
            Vec2::new(fill_rect.width(), (fill_rect.height() * 0.38).max(1.0)),
        );
        painter.rect_filled(
            hi_rect,
            cr,
            Color32::from_rgba_unmultiplied(255, 255, 255, 55),
        );
    }
}

/// Apply Win32 DWM dark mode, rounded corners, and Acrylic/Mica backdrop to the eframe window.
#[cfg(target_os = "windows")]
pub fn apply_win32_dwm_glass(frame: &eframe::Frame, style: GlassStyle, always_on_top: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };

    #[repr(C)]
    struct DwmMargins {
        cx_left_width: i32,
        cx_right_width: i32,
        cy_top_height: i32,
        cy_bottom_height: i32,
    }

    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = win32.hwnd.get() as *mut core::ffi::c_void;

    unsafe {
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &dark as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );

        let corner: i32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );

        let margins = DwmMargins {
            cx_left_width: -1,
            cx_right_width: -1,
            cy_top_height: -1,
            cy_bottom_height: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins as *const DwmMargins as *const _);

        let backdrop: i32 = match style {
            GlassStyle::ObsidianAcrylic => 3, // DWMSBT_TRANSIENTWINDOW (Acrylic)
            GlassStyle::MicaDark => 2,        // DWMSBT_MAINWINDOW (Mica)
            GlassStyle::TabbedMica => 4,      // DWMSBT_TABBEDWINDOW
            GlassStyle::FrostedSlate => 1,    // DWMSBT_NONE
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            &backdrop as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );

        let insert_after = if always_on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let _ = SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_win32_dwm_glass(_frame: &eframe::Frame, _style: GlassStyle, _always_on_top: bool) {}
