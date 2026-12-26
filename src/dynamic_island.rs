//! DynamicRust / MacDesk-inspired top-edge floating Liquid Glass **Dynamic Island**.
//!
//! Smoothly spring-morphs between a compact live-HUD pill (status pulse dot, clock,
//! CPU/RAM micro bars, battery glyph, transient toast banner) and an expanded control
//! hub (live CPU/RAM sparklines + ring gauges, Win32 media transport keys, quick
//! search trigger, and suite mode switcher).

use egui::{Align2, Color32, FontId, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::animations::{lerp_f32, pulse_wave, Spring};
use crate::glass_theme::{
    draw_battery_glyph, draw_curved_specular, draw_glow_pill, draw_liquid_pill, draw_micro_bar,
    draw_ring_gauge, draw_sparkline, metric_color, GlassPalette,
};

/// Suite modes targeted by the Dynamic Island switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandModeTarget {
    Files,
    Tasks,
    Cleaner,
    Launchpad,
    Desktop,
}

impl IslandModeTarget {
    pub fn label(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Tasks => "Tasks",
            Self::Cleaner => "Cleaner",
            Self::Launchpad => "Launchpad",
            Self::Desktop => "Desktop",
        }
    }

    pub const ALL: [Self; 5] = [
        Self::Files,
        Self::Tasks,
        Self::Cleaner,
        Self::Launchpad,
        Self::Desktop,
    ];
}

/// Action emitted by `DynamicIsland::ui`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandAction {
    None,
    SwitchMode(IslandModeTarget),
    OpenQuickSearch,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    ToggleMute,
    OpenShellSettings,
    TogglePinExpand,
}

/// Zero-allocation telemetry view passed into the Dynamic Island each frame.
#[derive(Debug, Clone)]
pub struct IslandTelemetry<'a> {
    pub cpu_percent: f32,
    pub ram_percent: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub on_ac_power: bool,
    pub process_count: usize,
    pub cpu_history: &'a [f32],
    pub ram_history: &'a [f32],
    pub clock_text: &'a str,
    pub date_text: &'a str,
    pub active_mode: IslandModeTarget,
}

/// Floating top-edge Liquid Glass pill with spring expansion and Win32 media keys.
pub struct DynamicIsland {
    pub expanded: bool,
    pub pinned: bool,
    pub is_playing_hint: bool,
    pub is_muted_hint: bool,
    expand_spring: Spring,
    width_spring: Spring,
    height_spring: Spring,
    toast_spring: Spring,
    toast_text: String,
    toast_accent: Color32,
    toast_remaining: f32,
    hover_grace: f32,
    hovered_last_frame: bool,
    elapsed: f32,
    /// Optional mini focus countdown timer inside the expanded hub.
    focus_timer_secs: f32,
    focus_timer_running: bool,
}

const COMPACT_W: f32 = 278.0_f32;
const TOAST_MIN_W: f32 = 368.0_f32;
const COMPACT_H: f32 = 34.0_f32;
const EXPANDED_W: f32 = 592.0_f32;
const EXPANDED_H: f32 = 204.0_f32;

impl DynamicIsland {
    pub fn new() -> Self {
        Self {
            expanded: false,
            pinned: false,
            is_playing_hint: false,
            is_muted_hint: false,
            expand_spring: Spring::island(0.0_f32),
            width_spring: Spring::island(COMPACT_W),
            height_spring: Spring::island(COMPACT_H),
            toast_spring: Spring::snappy(0.0_f32),
            toast_text: String::new(),
            toast_accent: GlassPalette::ACCENT_CYAN,
            toast_remaining: 0.0_f32,
            hover_grace: 0.0_f32,
            hovered_last_frame: false,
            elapsed: 0.0_f32,
            focus_timer_secs: 0.0_f32,
            focus_timer_running: false,
        }
    }

    /// Show a transient status/action toast inside the compact pill.
    pub fn show_toast(&mut self, msg: impl Into<String>, accent: Color32, duration_sec: f32) {
        self.toast_text = msg.into();
        self.toast_accent = accent;
        self.toast_remaining = duration_sec.max(0.4_f32);
        self.toast_spring.set_target(1.0_f32);
    }

    /// Explicitly expand or collapse the Dynamic Island.
    pub fn set_expanded(&mut self, expanded: bool) {
        self.expanded = expanded;
        if !expanded {
            self.pinned = false;
        }
    }

    /// Toggle pinned expansion of the Dynamic Island.
    pub fn toggle_expanded(&mut self) {
        if self.expanded && self.pinned {
            self.expanded = false;
            self.pinned = false;
        } else {
            self.expanded = true;
            self.pinned = true;
        }
    }

    pub fn is_hovered_or_expanded(&self) -> bool {
        self.hovered_last_frame || self.expanded || self.pinned
    }

    /// Advance spring physics, toast timer, and optional focus timer.
    /// Returns `true` if a repaint should be scheduled.
    pub fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.0_f32, 0.08_f32);
        let mut active = false;
        self.elapsed += dt;

        // Focus countdown timer
        if self.focus_timer_running && self.focus_timer_secs > 0.0_f32 {
            self.focus_timer_secs = (self.focus_timer_secs - dt).max(0.0_f32);
            active = true;
            if self.focus_timer_secs <= 0.0_f32 {
                self.focus_timer_running = false;
                self.show_toast("Focus timer complete", GlassPalette::ACCENT_EMERALD, 4.0_f32);
            }
        }

        // Toast countdown
        if self.toast_remaining > 0.0_f32 {
            self.toast_remaining = (self.toast_remaining - dt).max(0.0_f32);
            active = true;
            if self.toast_remaining <= 0.0_f32 {
                self.toast_spring.set_target(0.0_f32);
            }
        }

        // Hover collapse grace timer (prevents flicker near pill border)
        if !self.pinned && !self.hovered_last_frame && self.expanded {
            self.hover_grace = (self.hover_grace - dt).max(0.0_f32);
            active = true;
            if self.hover_grace <= 0.0_f32 {
                self.expanded = false;
            }
        }

        let toast_active = self.toast_remaining > 0.0_f32;
        let target_w = if self.expanded {
            EXPANDED_W
        } else if toast_active {
            let est = (self.toast_text.chars().count() as f32 * 6.8_f32 + 168.0_f32)
                .clamp(TOAST_MIN_W, 470.0_f32);
            est
        } else {
            COMPACT_W
        };
        let target_h = if self.expanded { EXPANDED_H } else { COMPACT_H };
        let target_exp = if self.expanded { 1.0_f32 } else { 0.0_f32 };

        self.expand_spring.set_target(target_exp);
        self.width_spring.set_target(target_w);
        self.height_spring.set_target(target_h);

        active |= self.expand_spring.step(dt);
        active |= self.width_spring.step(dt);
        active |= self.height_spring.step(dt);
        active |= self.toast_spring.step(dt);
        active
    }

    /// Dispatch a Win32 global media/volume virtual key via `keybd_event`.
    pub fn send_media_key(action: IslandAction) {
        let vk = match action {
            IslandAction::MediaPrev => 0xB1_u8,      // VK_MEDIA_PREV_TRACK
            IslandAction::MediaPlayPause => 0xB3_u8, // VK_MEDIA_PLAY_PAUSE
            IslandAction::MediaNext => 0xB0_u8,      // VK_MEDIA_NEXT_TRACK
            IslandAction::ToggleMute => 0xAD_u8,     // VK_VOLUME_MUTE
            _ => return,
        };
        send_virtual_key(vk);
    }

    /// Render the floating Dynamic Island overlay anchored at the top-center of the viewport.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        top_offset_y: f32,
        telemetry: &IslandTelemetry<'_>,
    ) -> IslandAction {
        let mut action = IslandAction::None;
        let screen_w = ctx.screen_rect().width();
        let max_w = (screen_w - 28.0_f32).max(260.0_f32);
        let pill_w = self.width_spring.value.clamp(220.0_f32, max_w);
        let pill_h = self.height_spring.value.clamp(30.0_f32, EXPANDED_H + 16.0_f32);
        let exp = self.expand_spring.value.clamp(0.0_f32, 1.0_f32);

        let area_resp = egui::Area::new(Id::new("dynamic_island_overlay"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0_f32, top_offset_y))
            .interactable(true)
            .show(ctx, |ui| {
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(pill_w, pill_h), Sense::click());

                // Track pointer inside expanded bounds (slightly generous margin avoids edge jitter)
                let pointer_inside = ctx.input(|i| {
                    i.pointer
                        .hover_pos()
                        .map_or(false, |p| rect.expand(6.0_f32).contains(p))
                });
                self.hovered_last_frame = pointer_inside;
                if pointer_inside {
                    self.hover_grace = 0.22_f32;
                    if !self.expanded && self.toast_remaining <= 0.0_f32 {
                        self.expanded = true;
                    }
                } else if resp.hovered() {
                    self.hover_grace = 0.22_f32;
                }

                // Visual shell: smooth Liquid Glass morph from capsule pill to rounded hub
                let accent_border = if self.toast_remaining > 0.0_f32 {
                    self.toast_accent
                } else if self.focus_timer_running {
                    GlassPalette::ACCENT_EMERALD
                } else if self.expanded {
                    Color32::from_rgba_unmultiplied(125, 211, 252, 90)
                } else {
                    Color32::from_rgba_unmultiplied(180, 210, 255, 28)
                };
                let fill_alpha = lerp_f32(226.0_f32, 238.0_f32, exp) as u8;
                let fill = Color32::from_rgba_unmultiplied(7, 10, 16, fill_alpha);
                let rim_alpha = lerp_f32(36.0_f32, 48.0_f32, exp) as u8;
                let shadow = lerp_f32(0.85_f32, 1.35_f32, exp);
                draw_liquid_pill(ui.painter(), rect, fill, accent_border, rim_alpha, shadow);

                // Subtle click on compact pill pins/expands
                if exp < 0.35_f32 && resp.clicked() {
                    self.toggle_expanded();
                    action = IslandAction::TogglePinExpand;
                }

                if exp < 0.42_f32 {
                    self.render_compact(ui, rect, telemetry);
                } else {
                    let content_alpha = ((exp - 0.38_f32) / 0.62_f32).clamp(0.0_f32, 1.0_f32);
                    let act = self.render_expanded(ui, rect, telemetry, content_alpha);
                    if act != IslandAction::None {
                        action = act;
                    }
                }
            });

        let _ = area_resp;
        action
    }

    fn render_compact(
        &self,
        ui: &mut egui::Ui,
        rect: Rect,
        telemetry: &IslandTelemetry<'_>,
    ) {
        let painter = ui.painter();
        let cy = rect.center().y;
        let pulse = pulse_wave(self.elapsed, if self.toast_remaining > 0.0_f32 { 1.4_f32 } else { 0.45_f32 });

        // Left glowing live status dot
        let dot_color = if self.toast_remaining > 0.0_f32 {
            self.toast_accent
        } else if self.focus_timer_running {
            GlassPalette::ACCENT_EMERALD
        } else if telemetry.cpu_percent >= 85.0_f32 {
            GlassPalette::ACCENT_ROSE
        } else {
            GlassPalette::ACCENT_CYAN
        };
        let dot_pos = Pos2::new(rect.min.x + 16.0_f32, cy);
        painter.circle_filled(
            dot_pos,
            4.5_f32 + pulse * 1.6_f32,
            Color32::from_rgba_unmultiplied(
                dot_color.r(),
                dot_color.g(),
                dot_color.b(),
                (40.0_f32 + 34.0_f32 * pulse) as u8,
            ),
        );
        painter.circle_filled(dot_pos, 3.0_f32, dot_color);

        // Clock (compact HH:MM or full string)
        let short_clock = short_clock_label(telemetry.clock_text);
        painter.text(
            Pos2::new(rect.min.x + 28.0_f32, cy),
            Align2::LEFT_CENTER,
            short_clock,
            FontId::monospace(12.5_f32),
            GlassPalette::TEXT_PRIMARY,
        );

        // Right cluster: battery glyph + percentage
        let batt_rect = Rect::from_center_size(
            Pos2::new(rect.max.x - 22.0_f32, cy),
            Vec2::new(20.0_f32, 11.0_f32),
        );
        draw_battery_glyph(painter, batt_rect, telemetry.battery_percent, telemetry.battery_charging);
        if let Some(pct) = telemetry.battery_percent {
            painter.text(
                Pos2::new(batt_rect.min.x - 5.0_f32, cy),
                Align2::RIGHT_CENTER,
                format!("{pct}%"),
                FontId::monospace(10.0_f32),
                GlassPalette::TEXT_SECONDARY,
            );
        }

        // Center content: toast ticker OR CPU/RAM micro bars + focus timer pill
        let right_edge = if telemetry.battery_percent.is_some() {
            batt_rect.min.x - 36.0_f32
        } else {
            batt_rect.min.x - 10.0_f32
        };
        let left_edge = rect.min.x + 82.0_f32;
        if right_edge > left_edge + 24.0_f32 {
            let toast_t = self.toast_spring.value.clamp(0.0_f32, 1.0_f32);
            if toast_t > 0.15_f32 && !self.toast_text.is_empty() {
                let c = Color32::from_rgba_unmultiplied(
                    self.toast_accent.r(),
                    self.toast_accent.g(),
                    self.toast_accent.b(),
                    (235.0_f32 * toast_t) as u8,
                );
                let max_chars = (((right_edge - left_edge) / 6.6_f32) as usize).max(6);
                let clipped = truncate_chars(&self.toast_text, max_chars);
                painter.text(
                    Pos2::new((left_edge + right_edge) * 0.5_f32, cy),
                    Align2::CENTER_CENTER,
                    clipped,
                    FontId::proportional(11.5_f32),
                    c,
                );
            } else if self.focus_timer_running {
                let mins = (self.focus_timer_secs / 60.0_f32).floor() as u32;
                let secs = (self.focus_timer_secs % 60.0_f32).floor() as u32;
                painter.text(
                    Pos2::new((left_edge + right_edge) * 0.5_f32, cy),
                    Align2::CENTER_CENTER,
                    format!("⏱ {:02}:{:02}", mins, secs),
                    FontId::monospace(11.0_f32),
                    GlassPalette::ACCENT_EMERALD,
                );
            } else {
                // Dual micro telemetry bars (CPU & RAM)
                let mid_x = (left_edge + right_edge) * 0.5_f32;
                let cpu_color = metric_color(telemetry.cpu_percent, GlassPalette::ACCENT_CYAN);
                let ram_color = metric_color(telemetry.ram_percent, GlassPalette::ACCENT_INDIGO);

                let cpu_bar = Rect::from_center_size(
                    Pos2::new(mid_x - 36.0_f32, cy),
                    Vec2::new(4.0_f32, 16.0_f32),
                );
                draw_micro_bar(painter, cpu_bar, telemetry.cpu_percent / 100.0_f32, cpu_color);
                painter.text(
                    Pos2::new(cpu_bar.max.x + 4.0_f32, cy),
                    Align2::LEFT_CENTER,
                    format!("C{:2.0}", telemetry.cpu_percent.clamp(0.0_f32, 99.0_f32)),
                    FontId::monospace(10.0_f32),
                    GlassPalette::TEXT_SECONDARY,
                );

                let ram_bar = Rect::from_center_size(
                    Pos2::new(mid_x + 12.0_f32, cy),
                    Vec2::new(4.0_f32, 16.0_f32),
                );
                draw_micro_bar(painter, ram_bar, telemetry.ram_percent / 100.0_f32, ram_color);
                painter.text(
                    Pos2::new(ram_bar.max.x + 4.0_f32, cy),
                    Align2::LEFT_CENTER,
                    format!("M{:2.0}", telemetry.ram_percent.clamp(0.0_f32, 99.0_f32)),
                    FontId::monospace(10.0_f32),
                    GlassPalette::TEXT_SECONDARY,
                );
            }
        }
    }

    fn render_expanded(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        telemetry: &IslandTelemetry<'_>,
        content_alpha: f32,
    ) -> IslandAction {
        let mut action = IslandAction::None;
        let inner = rect.shrink2(Vec2::new(16.0_f32, 11.0_f32));
        let alpha_u8 = (content_alpha * 255.0_f32).round().clamp(0.0_f32, 255.0_f32) as u8;
        let text_primary = Color32::from_rgba_unmultiplied(238, 242, 249, alpha_u8);
        let text_secondary = Color32::from_rgba_unmultiplied(156, 168, 190, alpha_u8);

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.set_opacity(content_alpha);

            // Header row: clock + date + procs + battery + pin + settings
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(telemetry.clock_text)
                        .monospace()
                        .strong()
                        .size(16.0_f32)
                        .color(text_primary),
                );
                ui.label(
                    egui::RichText::new(telemetry.date_text)
                        .size(11.0_f32)
                        .color(text_secondary),
                );
                ui.label(
                    egui::RichText::new(format!("• {} procs", telemetry.process_count))
                        .size(10.5_f32)
                        .color(GlassPalette::TEXT_MUTED),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close_btn = ui.small_button(egui::RichText::new("▲").size(10.0_f32));
                    if close_btn.on_hover_text("Collapse").clicked() {
                        self.set_expanded(false);
                    }

                    let pin_btn = ui.selectable_label(
                        self.pinned,
                        egui::RichText::new(if self.pinned { "📌" } else { "○" }).size(10.5_f32),
                    );
                    if pin_btn
                        .on_hover_text(if self.pinned { "Unpin hub" } else { "Pin hub open" })
                        .clicked()
                    {
                        self.pinned = !self.pinned;
                        action = IslandAction::TogglePinExpand;
                    }

                    if ui
                        .small_button(egui::RichText::new("⚙").size(11.0_f32))
                        .on_hover_text("Shell Settings")
                        .clicked()
                    {
                        action = IslandAction::OpenShellSettings;
                    }

                    let (b_rect, _) = ui.allocate_exact_size(Vec2::new(22.0_f32, 12.0_f32), Sense::hover());
                    draw_battery_glyph(
                        ui.painter(),
                        b_rect,
                        telemetry.battery_percent,
                        telemetry.battery_charging,
                    );
                    if let Some(pct) = telemetry.battery_percent {
                        ui.label(
                            egui::RichText::new(format!("{pct}%"))
                                .monospace()
                                .size(10.5_f32)
                                .color(text_secondary),
                        );
                    }
                });
            });

            ui.add_space(6.0_f32);

            // Sparkline Telemetry Row: CPU card + RAM card
            let card_gap = 8.0_f32;
            let avail_w = ui.available_width();
            let card_w = ((avail_w - card_gap) * 0.5_f32).max(120.0_f32);
            let card_h = 66.0_f32;
            let row_rect = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover()).0;

            let cpu_rect = Rect::from_min_size(row_rect.min, Vec2::new(card_w, card_h));
            let ram_rect = Rect::from_min_size(
                Pos2::new(row_rect.min.x + card_w + card_gap, row_rect.min.y),
                Vec2::new(card_w, card_h),
            );

            draw_island_telemetry_card(
                ui.painter(),
                cpu_rect,
                "CPU",
                &format!("{:4.1}%", telemetry.cpu_percent),
                "Processor Load",
                telemetry.cpu_percent / 100.0_f32,
                telemetry.cpu_history,
                metric_color(telemetry.cpu_percent, GlassPalette::ACCENT_CYAN),
            );
            draw_island_telemetry_card(
                ui.painter(),
                ram_rect,
                "RAM",
                &format!("{:4.1}%", telemetry.ram_percent),
                &format!("{:.1} / {:.1} GB", telemetry.ram_used_gb, telemetry.ram_total_gb),
                telemetry.ram_percent / 100.0_f32,
                telemetry.ram_history,
                metric_color(telemetry.ram_percent, GlassPalette::ACCENT_INDIGO),
            );

            // Clicking telemetry cards opens Tasks
            let cpu_click = ui.interact(cpu_rect, Id::new("island_cpu_card"), Sense::click());
            let ram_click = ui.interact(ram_rect, Id::new("island_ram_card"), Sense::click());
            if cpu_click.clicked() || ram_click.clicked() {
                action = IslandAction::SwitchMode(IslandModeTarget::Tasks);
            }

            ui.add_space(7.0_f32);

            // Controls row: Media keys + mini focus timer + Quick Search
            ui.horizontal(|ui| {
                if ui
                    .button(egui::RichText::new("⏮").size(12.0_f32))
                    .on_hover_text("Previous Track")
                    .clicked()
                {
                    Self::send_media_key(IslandAction::MediaPrev);
                    self.show_toast("Previous track", GlassPalette::ACCENT_CYAN, 1.8_f32);
                    action = IslandAction::MediaPrev;
                }

                let play_lbl = if self.is_playing_hint { "⏸ Pause" } else { "▶ Play" };
                if ui
                    .button(egui::RichText::new(play_lbl).size(11.5_f32))
                    .on_hover_text("Play / Pause Media")
                    .clicked()
                {
                    self.is_playing_hint = !self.is_playing_hint;
                    Self::send_media_key(IslandAction::MediaPlayPause);
                    self.show_toast(
                        if self.is_playing_hint { "Media Play" } else { "Media Pause" },
                        GlassPalette::ACCENT_CYAN,
                        1.8_f32,
                    );
                    action = IslandAction::MediaPlayPause;
                }

                if ui
                    .button(egui::RichText::new("⏭").size(12.0_f32))
                    .on_hover_text("Next Track")
                    .clicked()
                {
                    Self::send_media_key(IslandAction::MediaNext);
                    self.show_toast("Next track", GlassPalette::ACCENT_CYAN, 1.8_f32);
                    action = IslandAction::MediaNext;
                }

                let mute_lbl = if self.is_muted_hint { "🔇" } else { "🔊" };
                if ui
                    .selectable_label(self.is_muted_hint, egui::RichText::new(mute_lbl).size(12.0_f32))
                    .on_hover_text("Mute / Unmute")
                    .clicked()
                {
                    self.is_muted_hint = !self.is_muted_hint;
                    Self::send_media_key(IslandAction::ToggleMute);
                    self.show_toast(
                        if self.is_muted_hint { "Audio Muted" } else { "Audio Unmuted" },
                        if self.is_muted_hint { GlassPalette::ACCENT_AMBER } else { GlassPalette::ACCENT_EMERALD },
                        1.8_f32,
                    );
                    action = IslandAction::ToggleMute;
                }

                ui.separator();

                // Mini focus timer steppers
                let timer_label = if self.focus_timer_secs > 0.0_f32 {
                    let m = (self.focus_timer_secs / 60.0_f32).floor() as u32;
                    let s = (self.focus_timer_secs % 60.0_f32).floor() as u32;
                    format!("{:02}:{:02}", m, s)
                } else {
                    "Timer".to_string()
                };
                if ui
                    .selectable_label(
                        self.focus_timer_running,
                        egui::RichText::new(format!("⏱ {timer_label}")).monospace().size(11.0_f32),
                    )
                    .on_hover_text("Start / Pause Focus Timer")
                    .clicked()
                {
                    if self.focus_timer_secs <= 0.0_f32 {
                        self.focus_timer_secs = 5.0_f32 * 60.0_f32;
                    }
                    self.focus_timer_running = !self.focus_timer_running;
                }
                if ui.small_button("+5m").on_hover_text("Add 5 minutes").clicked() {
                    self.focus_timer_secs = (self.focus_timer_secs + 300.0_f32).min(3600.0_f32);
                    self.focus_timer_running = true;
                }
                if self.focus_timer_secs > 0.0_f32 && ui.small_button("✕").on_hover_text("Reset timer").clicked() {
                    self.focus_timer_secs = 0.0_f32;
                    self.focus_timer_running = false;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            egui::RichText::new("⌕ Search  Ctrl+K")
                                .size(11.0_f32)
                                .color(GlassPalette::ACCENT_CYAN),
                        )
                        .clicked()
                    {
                        action = IslandAction::OpenQuickSearch;
                    }
                });
            });

            ui.add_space(6.0_f32);

            // Suite Mode Switcher Pills
            ui.horizontal(|ui| {
                let n = IslandModeTarget::ALL.len() as f32;
                let spacing = 6.0_f32;
                let pill_w = ((ui.available_width() - spacing * (n - 1.0_f32)) / n).max(56.0_f32);
                for (i, mode) in IslandModeTarget::ALL.iter().copied().enumerate() {
                    let active = mode == telemetry.active_mode;
                    let (m_rect, m_resp) =
                        ui.allocate_exact_size(Vec2::new(pill_w, 26.0_f32), Sense::click());
                    if active {
                        draw_glow_pill(ui.painter(), m_rect, GlassPalette::ACCENT_CYAN, 0.95_f32);
                    } else if m_resp.hovered() {
                        draw_glow_pill(ui.painter(), m_rect, GlassPalette::ACCENT_CYAN, 0.40_f32);
                    } else {
                        ui.painter().rect_filled(
                            m_rect,
                            egui::CornerRadius::same(8),
                            Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                        );
                        ui.painter().rect_stroke(
                            m_rect,
                            egui::CornerRadius::same(8),
                            Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 18)),
                            StrokeKind::Inside,
                        );
                    }
                    ui.painter().text(
                        m_rect.center(),
                        Align2::CENTER_CENTER,
                        format!("{}  Ctrl+{}", mode.label(), i + 1),
                        FontId::proportional(10.5_f32),
                        if active { Color32::WHITE } else { text_secondary },
                    );
                    if m_resp.clicked() {
                        action = IslandAction::SwitchMode(mode);
                    }
                    if i + 1 < IslandModeTarget::ALL.len() {
                        ui.add_space(spacing - 6.0_f32);
                    }
                }
            });
        });

        action
    }
}

impl Default for DynamicIsland {
    fn default() -> Self {
        Self::new()
    }
}

fn draw_island_telemetry_card(
    painter: &egui::Painter,
    rect: Rect,
    title: &str,
    value_text: &str,
    subtitle: &str,
    ratio: f32,
    history: &[f32],
    accent: Color32,
) {
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(11),
        Color32::from_rgba_unmultiplied(16, 22, 34, 175),
    );
    draw_curved_specular(painter, rect, 11.0_f32, 0.55_f32);
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(11),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
        StrokeKind::Inside,
    );

    let ring_center = Pos2::new(rect.min.x + 28.0_f32, rect.center().y);
    draw_ring_gauge(
        painter,
        ring_center,
        18.0_f32,
        3.2_f32,
        ratio,
        accent,
        Color32::from_rgba_unmultiplied(255, 255, 255, 22),
    );
    painter.text(
        ring_center,
        Align2::CENTER_CENTER,
        title,
        FontId::monospace(9.0_f32),
        GlassPalette::TEXT_PRIMARY,
    );

    let info_x = rect.min.x + 56.0_f32;
    painter.text(
        Pos2::new(info_x, rect.min.y + 18.0_f32),
        Align2::LEFT_CENTER,
        value_text,
        FontId::monospace(14.0_f32),
        accent,
    );
    painter.text(
        Pos2::new(info_x, rect.min.y + 34.0_f32),
        Align2::LEFT_CENTER,
        subtitle,
        FontId::proportional(9.5_f32),
        GlassPalette::TEXT_MUTED,
    );

    let spark_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + 124.0_f32, rect.min.y + 12.0_f32),
        Pos2::new(rect.max.x - 10.0_f32, rect.max.y - 10.0_f32),
    );
    if spark_rect.width() > 28.0_f32 {
        draw_sparkline(painter, spark_rect, history, 100.0_f32, accent, 58, true);
    }
}

fn short_clock_label(full: &str) -> &str {
    if full.len() >= 5 && full.as_bytes().get(2) == Some(&b':') {
        &full[..5]
    } else if full.is_empty() {
        "--:--"
    } else {
        full
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() && max_chars > 1 {
        let trimmed: String = head.chars().take(max_chars - 1).collect();
        format!("{trimmed}…")
    } else {
        head
    }
}

#[cfg(target_os = "windows")]
fn send_virtual_key(vk: u8) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP};
    unsafe {
        keybd_event(vk, 0, 0, 0);
        keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
    }
}

#[cfg(not(target_os = "windows"))]
fn send_virtual_key(_vk: u8) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_spring_expand_and_toast() {
        let mut island = DynamicIsland::new();
        assert!(!island.expanded);
        island.toggle_expanded();
        assert!(island.expanded && island.pinned);
        for _ in 0..90 {
            island.step(1.0_f32 / 60.0_f32);
        }
        assert!(island.expand_spring.value > 0.95_f32);
        assert!(island.width_spring.value > EXPANDED_W - 10.0_f32);

        island.toggle_expanded();
        island.show_toast("Saved", GlassPalette::ACCENT_EMERALD, 1.0_f32);
        assert!(island.toast_remaining > 0.0_f32);
        for _ in 0..90 {
            island.step(1.0_f32 / 60.0_f32);
        }
        assert_eq!(island.toast_remaining, 0.0_f32);
    }

    #[test]
    fn short_clock_slices_hh_mm() {
        assert_eq!(short_clock_label("21:45:12"), "21:45");
        assert_eq!(short_clock_label(""), "--:--");
    }
}
