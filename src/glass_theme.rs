//! Rust-Glass Liquid Glass visual design system & Win32 DWM backdrop controller.
//!
//! Delivers multi-layer translucent obsidian surfaces with curved specular
//! top-edge sheen, crisp inner Fresnel rims, soft layered shadows, and vector
//! telemetry helpers (sparklines, ring gauges, micro bars, battery glyphs).

use egui::{
    epaint::PathShape, Color32, CornerRadius, Margin, Mesh, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind, Vec2,
};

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

/// Core Rust-Glass Liquid Glass palette constants.
pub struct GlassPalette;

impl GlassPalette {
    pub const OBSIDIAN_DEEP: Color32 = Color32::from_rgba_premultiplied(4, 6, 10, 222);
    pub const OBSIDIAN_GLASS: Color32 = Color32::from_rgba_premultiplied(9, 11, 17, 198);
    pub const BG_BASE: Color32 = Color32::from_rgba_premultiplied(8, 10, 16, 175);
    pub const PANEL_DARK: Color32 = Color32::from_rgba_premultiplied(13, 17, 26, 185);
    pub const PANEL_ELEVATED: Color32 = Color32::from_rgba_premultiplied(20, 26, 38, 205);
    pub const PANEL_CARD: Color32 = Color32::from_rgba_premultiplied(24, 30, 44, 155);
    pub const RIM_LIGHT: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 28);
    pub const RIM_SUBTLE: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 14);
    pub const FRESNEL_TOP: Color32 = Color32::from_rgba_premultiplied(50, 52, 56, 56);
    pub const FRESNEL_SIDE: Color32 = Color32::from_rgba_premultiplied(19, 21, 24, 24);
    pub const SPECULAR_STRONG: Color32 = Color32::from_rgba_premultiplied(62, 62, 62, 62);
    pub const SHADOW_DARK: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 115);

    pub const ACCENT_CYAN: Color32 = Color32::from_rgb(56, 189, 248);
    pub const ACCENT_INDIGO: Color32 = Color32::from_rgb(129, 140, 248);
    pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(167, 139, 250);
    pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(52, 211, 153);
    pub const ACCENT_AMBER: Color32 = Color32::from_rgb(251, 191, 36);
    pub const ACCENT_ROSE: Color32 = Color32::from_rgb(251, 113, 133);

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(238, 242, 249);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(156, 168, 190);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(98, 112, 136);
}

#[inline]
fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

#[inline]
fn scale_alpha(a: u8, factor: f32) -> u8 {
    (a as f32 * factor).round().clamp(0.0_f32, 255.0_f32) as u8
}

/// Applies transparent dark Liquid Glass visuals to `egui::Context` so Win32 DWM glass shows through.
pub fn apply_egui_glass_style(ctx: &egui::Context, style_mode: GlassStyle) {
    let mut visuals = egui::Visuals::dark();
    let base_alpha = match style_mode {
        GlassStyle::ObsidianAcrylic => 136,
        GlassStyle::MicaDark => 152,
        GlassStyle::TabbedMica => 148,
        GlassStyle::FrostedSlate => 228,
    };
    visuals.panel_fill = Color32::from_rgba_unmultiplied(8, 11, 18, base_alpha);
    visuals.window_fill = Color32::from_rgba_unmultiplied(12, 16, 26, 224);
    visuals.extreme_bg_color = Color32::from_rgba_unmultiplied(5, 7, 12, 208);
    visuals.faint_bg_color = Color32::from_rgba_unmultiplied(255, 255, 255, 8);
    visuals.window_stroke = Stroke::new(1.0_f32, GlassPalette::RIM_LIGHT);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.menu_corner_radius = CornerRadius::same(12);

    visuals.widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, GlassPalette::TEXT_SECONDARY);

    visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 11);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 8);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 16));
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, GlassPalette::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(9);

    visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 30);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 22);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(125, 211, 252, 95));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, GlassPalette::TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(9);

    visuals.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 50);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, GlassPalette::ACCENT_CYAN);
    visuals.widgets.active.corner_radius = CornerRadius::same(9);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 56);
    visuals.selection.stroke = Stroke::new(1.0_f32, GlassPalette::ACCENT_CYAN);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(6.0_f32, 4.0_f32);
    style.spacing.button_padding = Vec2::new(10.0_f32, 5.0_f32);
    style.spacing.window_margin = Margin::same(10);
    ctx.set_style(style);
}

/// Draw a multi-pass soft drop shadow beneath a floating glass surface.
pub fn draw_soft_shadow(painter: &Painter, rect: Rect, rounding: f32, elevation: f32) {
    if elevation <= 0.01_f32 || rect.width() < 4.0_f32 || rect.height() < 4.0_f32 {
        return;
    }
    let e = elevation.clamp(0.0_f32, 2.5_f32);
    let layers: [(f32, f32, u8); 3] = [
        (2.0_f32 * e, 1.5_f32 * e, 48),
        (5.5_f32 * e, 3.5_f32 * e, 28),
        (10.0_f32 * e, 6.0_f32 * e, 14),
    ];
    for (spread, y_off, alpha) in layers {
        let s_rect = Rect::from_min_max(
            Pos2::new(rect.min.x - spread, rect.min.y - spread * 0.45_f32 + y_off),
            Pos2::new(rect.max.x + spread, rect.max.y + spread * 0.75_f32 + y_off),
        );
        let r = (rounding + spread * 0.7_f32).clamp(0.0_f32, 255.0_f32) as u8;
        painter.rect_filled(
            s_rect,
            CornerRadius::same(r),
            Color32::from_rgba_unmultiplied(0, 0, 0, scale_alpha(alpha, e.min(1.4_f32))),
        );
    }
}

/// Draw a curved specular top-edge sheen following a rounded rectangle's corners.
pub fn draw_curved_specular(painter: &Painter, rect: Rect, rounding: f32, intensity: f32) {
    if intensity <= 0.01_f32 || rect.width() < 14.0_f32 || rect.height() < 10.0_f32 {
        return;
    }
    let r = rounding.min(rect.width() * 0.5_f32).min(rect.height() * 0.5_f32);
    let top_band_h = (rect.height() * 0.36_f32).clamp(4.0_f32, 28.0_f32);

    // Soft glossy upper wash clipped visually inside the top corners
    let inset_x = (r * 0.32_f32).max(2.0_f32);
    let wash_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + inset_x, rect.min.y + 1.0_f32),
        Pos2::new(rect.max.x - inset_x, rect.min.y + top_band_h),
    );
    if wash_rect.width() > 6.0_f32 && wash_rect.height() > 2.0_f32 {
        let mut mesh = Mesh::default();
        let top_c = Color32::from_rgba_unmultiplied(
            232,
            242,
            255,
            scale_alpha(30, intensity),
        );
        let bot_c = Color32::from_rgba_unmultiplied(232, 242, 255, 0);
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(wash_rect.left_top(), top_c);
        mesh.colored_vertex(wash_rect.right_top(), top_c);
        mesh.colored_vertex(wash_rect.right_bottom(), bot_c);
        mesh.colored_vertex(wash_rect.left_bottom(), bot_c);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
        painter.add(Shape::mesh(mesh));
    }

    // Crisp curved Fresnel specular arc across top-left corner, flat top, and top-right corner
    let arc_steps = 5_usize;
    let arc_r = (r - 1.0_f32).max(2.0_f32);
    let mut pts = Vec::with_capacity(arc_steps * 2 + 2);
    let y_top = rect.min.y + 1.0_f32;
    let lc = Pos2::new(rect.min.x + 1.0_f32 + arc_r, y_top + arc_r);
    let rc = Pos2::new(rect.max.x - 1.0_f32 - arc_r, y_top + arc_r);

    if arc_r > 2.5_f32 && rect.width() > arc_r * 2.2_f32 {
        for i in 0..=arc_steps {
            let t = i as f32 / arc_steps as f32;
            let ang = std::f32::consts::PI * (1.28_f32 + t * 0.22_f32);
            pts.push(Pos2::new(lc.x + ang.cos() * arc_r, lc.y + ang.sin() * arc_r));
        }
        for i in 0..=arc_steps {
            let t = i as f32 / arc_steps as f32;
            let ang = std::f32::consts::PI * (1.5_f32 + t * 0.22_f32);
            pts.push(Pos2::new(rc.x + ang.cos() * arc_r, rc.y + ang.sin() * arc_r));
        }
    } else {
        let inset = r.max(4.0_f32).min(rect.width() * 0.25_f32);
        pts.push(Pos2::new(rect.min.x + inset, y_top));
        pts.push(Pos2::new(rect.max.x - inset, y_top));
    }

    if pts.len() >= 2 {
        painter.add(Shape::Path(PathShape::line(
            pts,
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(240, 246, 255, scale_alpha(66, intensity)),
            ),
        )));
    }
}

/// Draw a full **MasterKPG/rust-glass Liquid Glass** panel with multi-layer
/// obsidian fill, soft elevation shadow, subtle lower depth gradient, caustic
/// accent tint, curved top-edge specular sheen, and crisp inner Fresnel rim.
pub fn draw_liquid_glass_panel(
    painter: &Painter,
    rect: Rect,
    rounding: u8,
    fill: Color32,
    border: Color32,
    accent_tint: Color32,
    elevation: f32,
) {
    if rect.width() < 2.0_f32 || rect.height() < 2.0_f32 {
        return;
    }
    let cr = CornerRadius::same(rounding);
    let r_f = rounding as f32;

    // 1. Soft multi-layer elevation shadow
    if elevation > 0.01_f32 {
        draw_soft_shadow(painter, rect, r_f, elevation);
    }

    // 2. Primary translucent obsidian base
    painter.rect_filled(rect, cr, fill);

    // 3. Convex vertical shade gradient (slightly cooler light top, deeper obsidian bottom)
    if rect.height() > 16.0_f32 && rect.width() > 16.0_f32 {
        let inset_r = r_f * 0.25_f32;
        let grad_rect = Rect::from_min_max(
            Pos2::new(rect.min.x + inset_r, rect.min.y + 1.0_f32),
            Pos2::new(rect.max.x - inset_r, rect.max.y - 1.0_f32),
        );
        let mut mesh = Mesh::default();
        let top_tint = with_alpha(accent_tint, 14);
        let mid_c = Color32::TRANSPARENT;
        let bot_shade = Color32::from_rgba_unmultiplied(2, 4, 8, 38);
        let mid_y = grad_rect.min.y + grad_rect.height() * 0.45_f32;
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(grad_rect.left_top(), top_tint);
        mesh.colored_vertex(grad_rect.right_top(), Color32::from_rgba_unmultiplied(255, 255, 255, 6));
        mesh.colored_vertex(Pos2::new(grad_rect.right(), mid_y), mid_c);
        mesh.colored_vertex(Pos2::new(grad_rect.left(), mid_y), mid_c);
        mesh.colored_vertex(grad_rect.right_bottom(), bot_shade);
        mesh.colored_vertex(grad_rect.left_bottom(), bot_shade);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
        mesh.add_triangle(base + 3, base + 2, base + 4);
        mesh.add_triangle(base + 3, base + 4, base + 5);
        painter.add(Shape::mesh(mesh));
    }

    // 4. Curved specular top-edge sheen
    draw_curved_specular(painter, rect, r_f, 0.85_f32);

    // 5. Crisp inner Fresnel rim (1px inset)
    if rect.width() > 8.0_f32 && rect.height() > 8.0_f32 {
        let inner_cr = CornerRadius::same(rounding.saturating_sub(1));
        painter.rect_stroke(
            rect.shrink(1.0_f32),
            inner_cr,
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(220, 234, 255, 16)),
            StrokeKind::Inside,
        );
    }

    // 6. Outer hairline border
    painter.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
}

/// Draw a translucent Liquid Glass panel (backwards-compatible helper).
pub fn draw_glass_panel(
    painter: &Painter,
    rect: Rect,
    rounding: u8,
    fill: Color32,
    border: Color32,
    top_specular: bool,
) {
    if top_specular {
        draw_liquid_glass_panel(
            painter,
            rect,
            rounding,
            fill,
            border,
            Color32::from_rgb(160, 195, 255),
            0.35_f32,
        );
    } else {
        let cr = CornerRadius::same(rounding);
        painter.rect_filled(rect, cr, fill);
        painter.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    }
}

/// Draw a capsule-shaped Liquid Glass pill (ideal for Dynamic Island & floating chips).
pub fn draw_liquid_pill(
    painter: &Painter,
    rect: Rect,
    fill: Color32,
    accent: Color32,
    rim_alpha: u8,
    shadow_strength: f32,
) {
    if rect.width() < 4.0_f32 || rect.height() < 4.0_f32 {
        return;
    }
    let r_f = (rect.height() * 0.5_f32).min(rect.width() * 0.5_f32).min(34.0_f32);
    let r_u8 = r_f.round().clamp(0.0_f32, 255.0_f32) as u8;
    let cr = CornerRadius::same(r_u8);

    // Outer ambient shadow
    if shadow_strength > 0.01_f32 {
        draw_soft_shadow(painter, rect, r_f, shadow_strength);
    }

    // Subtle accent perimeter bloom
    if accent.a() > 0 {
        painter.rect_stroke(
            rect.expand(0.8_f32),
            CornerRadius::same(r_u8.saturating_add(1)),
            Stroke::new(1.4_f32, with_alpha(accent, scale_alpha(accent.a(), 0.35_f32))),
            StrokeKind::Outside,
        );
    }

    // Translucent obsidian core
    painter.rect_filled(rect, cr, fill);

    // Curved specular sheen
    draw_curved_specular(painter, rect, r_f, 1.0_f32);

    // Inner Fresnel highlight ring
    painter.rect_stroke(
        rect.shrink(1.0_f32),
        CornerRadius::same(r_u8.saturating_sub(1)),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(230, 240, 255, rim_alpha / 2)),
        StrokeKind::Inside,
    );

    // Outer crisp rim
    painter.rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, rim_alpha)),
        StrokeKind::Inside,
    );
}

/// Draw a glowing, spring-animated selection or active-tab pill.
pub fn draw_glow_pill(painter: &Painter, rect: Rect, accent: Color32, intensity: f32) {
    if rect.width() < 2.0_f32 || rect.height() < 2.0_f32 || intensity <= 0.01_f32 {
        return;
    }
    let alpha_fill = (36.0_f32 * intensity).round().clamp(0.0_f32, 255.0_f32) as u8;
    let alpha_stroke = (128.0_f32 * intensity).round().clamp(0.0_f32, 255.0_f32) as u8;
    let alpha_glow = (20.0_f32 * intensity).round().clamp(0.0_f32, 255.0_f32) as u8;
    let alpha_outer = (10.0_f32 * intensity).round().clamp(0.0_f32, 255.0_f32) as u8;

    painter.rect_filled(
        rect.expand(4.0_f32),
        CornerRadius::same(12),
        with_alpha(accent, alpha_outer),
    );
    painter.rect_filled(
        rect.expand(2.0_f32),
        CornerRadius::same(10),
        with_alpha(accent, alpha_glow),
    );
    painter.rect_filled(rect, CornerRadius::same(8), with_alpha(accent, alpha_fill));
    draw_curved_specular(painter, rect, 8.0_f32, intensity * 0.45_f32);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, with_alpha(accent, alpha_stroke)),
        StrokeKind::Inside,
    );
}

/// Draw an animated drive storage usage bar with threshold color coding.
pub fn draw_storage_bar(painter: &Painter, rect: Rect, used_ratio: f32, animated_ratio: f32) {
    let ratio = animated_ratio.clamp(0.0_f32, 1.0_f32);
    let r = (rect.height() * 0.5_f32).round() as u8;
    let cr = CornerRadius::same(r);
    painter.rect_filled(rect, cr, Color32::from_rgba_unmultiplied(255, 255, 255, 16));
    painter.rect_stroke(
        rect,
        cr,
        Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 14)),
        StrokeKind::Inside,
    );

    if ratio > 0.005_f32 {
        let bar_color = if used_ratio >= 0.90_f32 {
            GlassPalette::ACCENT_ROSE
        } else if used_ratio >= 0.75_f32 {
            GlassPalette::ACCENT_AMBER
        } else {
            GlassPalette::ACCENT_CYAN
        };
        let fill_w = (rect.width() * ratio).max(rect.height()).min(rect.width());
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        painter.rect_filled(fill_rect, cr, bar_color);

        // Specular highlight along top of progress bar
        let hi_rect = Rect::from_min_size(
            Pos2::new(fill_rect.min.x + 1.0_f32, fill_rect.min.y + 0.5_f32),
            Vec2::new((fill_rect.width() - 2.0_f32).max(1.0_f32), (fill_rect.height() * 0.36_f32).max(1.0_f32)),
        );
        painter.rect_filled(
            hi_rect,
            cr,
            Color32::from_rgba_unmultiplied(255, 255, 255, 68),
        );
    }
}

/// Draw a live telemetry sparkline with smooth area gradient fill and endpoint halo dot.
pub fn draw_sparkline(
    painter: &Painter,
    rect: Rect,
    samples: &[f32],
    max_value: f32,
    color: Color32,
    fill_alpha: u8,
    show_dot: bool,
) {
    if rect.width() < 12.0_f32 || rect.height() < 8.0_f32 {
        return;
    }

    // Subtle horizontal reference gridlines (25% / 50% / 75%)
    for frac in [0.25_f32, 0.5_f32, 0.75_f32] {
        let y = rect.max.y - rect.height() * frac;
        painter.line_segment(
            [Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y)],
            Stroke::new(0.6_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 11)),
        );
    }

    if samples.len() < 2 {
        let y = rect.max.y - 2.0_f32;
        painter.line_segment(
            [Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y)],
            Stroke::new(1.2_f32, with_alpha(color, 110)),
        );
        return;
    }

    let max_v = max_value.max(1.0_f32);
    let pad_top = 3.0_f32;
    let pad_bot = 2.0_f32;
    let usable_h = (rect.height() - pad_top - pad_bot).max(2.0_f32);
    let count = samples.len();
    let step_x = rect.width() / (count - 1) as f32;

    let mut pts = Vec::with_capacity(count);
    for (i, &val) in samples.iter().enumerate() {
        let x = rect.min.x + i as f32 * step_x;
        let norm = (val / max_v).clamp(0.0_f32, 1.0_f32);
        let y = rect.max.y - pad_bot - norm * usable_h;
        pts.push(Pos2::new(x, y));
    }

    // Translucent gradient area fill beneath the line
    if fill_alpha > 0 {
        let mut mesh = Mesh::default();
        let top_base = with_alpha(color, fill_alpha);
        let bot_c = with_alpha(color, 0);
        for pair in pts.windows(2) {
            let p0 = pair[0];
            let p1 = pair[1];
            let b0 = Pos2::new(p0.x, rect.max.y);
            let b1 = Pos2::new(p1.x, rect.max.y);
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(p0, top_base);
            mesh.colored_vertex(p1, top_base);
            mesh.colored_vertex(b1, bot_c);
            mesh.colored_vertex(b0, bot_c);
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        }
        painter.add(Shape::mesh(mesh));
    }

    // Crisp outer soft glow pass + sharp core line
    painter.add(Shape::Path(PathShape::line(
        pts.clone(),
        Stroke::new(3.0_f32, with_alpha(color, 34)),
    )));
    painter.add(Shape::Path(PathShape::line(
        pts.clone(),
        Stroke::new(1.5_f32, color),
    )));

    // Live endpoint dot with glow halo
    if show_dot {
        if let Some(&last) = pts.last() {
            painter.circle_filled(last, 5.0_f32, with_alpha(color, 44));
            painter.circle_filled(last, 2.6_f32, Color32::WHITE);
            painter.circle_stroke(last, 2.6_f32, Stroke::new(1.0_f32, color));
        }
    }
}

/// Draw a smooth circular ring gauge starting at 12 o'clock.
pub fn draw_ring_gauge(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    thickness: f32,
    ratio: f32,
    color: Color32,
    track_color: Color32,
) {
    if radius < 3.0_f32 || thickness < 1.0_f32 {
        return;
    }
    let ratio = ratio.clamp(0.0_f32, 1.0_f32);
    painter.circle_stroke(center, radius, Stroke::new(thickness, track_color));

    if ratio <= 0.005_f32 {
        return;
    }
    let segments = ((ratio * 44.0_f32).ceil() as usize).max(4);
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = std::f32::consts::TAU * ratio;
    let mut pts = Vec::with_capacity(segments + 1);
    for i in 0..=segments {
        let a = start + sweep * (i as f32 / segments as f32);
        pts.push(Pos2::new(
            center.x + a.cos() * radius,
            center.y + a.sin() * radius,
        ));
    }

    // Soft glow behind arc
    painter.add(Shape::Path(PathShape::line(
        pts.clone(),
        Stroke::new(thickness + 2.4_f32, with_alpha(color, 38)),
    )));
    painter.add(Shape::Path(PathShape::line(
        pts.clone(),
        Stroke::new(thickness, color),
    )));

    // Rounded end caps
    if let Some(&first) = pts.first() {
        painter.circle_filled(first, thickness * 0.5_f32, color);
    }
    if let Some(&last) = pts.last() {
        painter.circle_filled(last, thickness * 0.5_f32, color);
    }
}

/// Draw a compact micro telemetry bar (auto vertical or horizontal based on aspect ratio).
pub fn draw_micro_bar(painter: &Painter, rect: Rect, ratio: f32, color: Color32) {
    let ratio = ratio.clamp(0.0_f32, 1.0_f32);
    let cr = CornerRadius::same((rect.width().min(rect.height()) * 0.5_f32).round().max(1.0_f32) as u8);
    painter.rect_filled(rect, cr, Color32::from_rgba_unmultiplied(255, 255, 255, 24));
    if ratio <= 0.01_f32 {
        return;
    }
    let fill_rect = if rect.height() >= rect.width() {
        let h = (rect.height() * ratio).max(rect.width()).min(rect.height());
        Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - h), rect.max)
    } else {
        let w = (rect.width() * ratio).max(rect.height()).min(rect.width());
        Rect::from_min_max(rect.min, Pos2::new(rect.min.x + w, rect.max.y))
    };
    painter.rect_filled(fill_rect, cr, color);
}

/// Draw a crisp vector battery icon with dynamic charge level and optional charging bolt.
pub fn draw_battery_glyph(painter: &Painter, rect: Rect, percent: Option<u8>, charging: bool) {
    let nub_w = (rect.height() * 0.2_f32).clamp(1.5_f32, 3.0_f32);
    let body = Rect::from_min_max(
        rect.min,
        Pos2::new((rect.max.x - nub_w - 1.0_f32).max(rect.min.x + 8.0_f32), rect.max.y),
    );
    let nub = Rect::from_center_size(
        Pos2::new(body.max.x + 1.0_f32 + nub_w * 0.5_f32, body.center().y),
        Vec2::new(nub_w, body.height() * 0.44_f32),
    );
    let stroke_c = Color32::from_rgba_unmultiplied(235, 242, 255, 165);
    painter.rect_stroke(body, CornerRadius::same(3), Stroke::new(1.0_f32, stroke_c), StrokeKind::Inside);
    painter.rect_filled(nub, CornerRadius::same(1), stroke_c);

    let pct = percent.unwrap_or(100).min(100);
    let ratio = pct as f32 / 100.0_f32;
    let fill_color = if charging {
        GlassPalette::ACCENT_EMERALD
    } else if pct <= 18 {
        GlassPalette::ACCENT_ROSE
    } else if pct <= 35 {
        GlassPalette::ACCENT_AMBER
    } else {
        Color32::from_rgb(228, 238, 252)
    };

    let inner = body.shrink(2.0_f32);
    if inner.width() > 2.0_f32 && inner.height() > 2.0_f32 {
        let fill_w = (inner.width() * ratio).max(1.5_f32);
        let fill_rect = Rect::from_min_size(inner.min, Vec2::new(fill_w, inner.height()));
        painter.rect_filled(fill_rect, CornerRadius::same(1), fill_color);
    }

    if charging {
        let c = body.center();
        let bolt = vec![
            Pos2::new(c.x + 1.2_f32, c.y - body.height() * 0.34_f32),
            Pos2::new(c.x - 1.8_f32, c.y + 0.4_f32),
            Pos2::new(c.x + 0.2_f32, c.y + 0.4_f32),
            Pos2::new(c.x - 1.2_f32, c.y + body.height() * 0.34_f32),
        ];
        painter.add(Shape::Path(PathShape::line(
            bolt,
            Stroke::new(1.3_f32, Color32::WHITE),
        )));
    }
}

/// Draw a full-screen dark frosted veil with delicate obsidian radial light pools.
pub fn draw_frosted_backdrop(painter: &Painter, rect: Rect, darkness: u8, accent: Color32) {
    painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(6, 9, 15, darkness));
    // Soft ambient radial pools (subtle depth without neon distraction)
    let alpha_pool = (darkness as f32 * 0.08_f32).round().clamp(0.0_f32, 26.0_f32) as u8;
    let r = rect.width().max(rect.height()) * 0.42_f32;
    painter.circle_filled(
        Pos2::new(rect.min.x + rect.width() * 0.22_f32, rect.min.y + rect.height() * 0.18_f32),
        r,
        with_alpha(accent, alpha_pool),
    );
    painter.circle_filled(
        Pos2::new(rect.max.x - rect.width() * 0.18_f32, rect.max.y - rect.height() * 0.20_f32),
        r * 0.85_f32,
        Color32::from_rgba_unmultiplied(129, 140, 248, alpha_pool.saturating_sub(4)),
    );
}

/// Pick a semantic telemetry color for a 0..100 usage percentage.
#[inline]
pub fn metric_color(percent: f32, default_accent: Color32) -> Color32 {
    if percent >= 88.0_f32 {
        GlassPalette::ACCENT_ROSE
    } else if percent >= 68.0_f32 {
        GlassPalette::ACCENT_AMBER
    } else {
        default_accent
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
