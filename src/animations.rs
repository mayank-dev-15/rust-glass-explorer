//! Frame-rate independent spring physics and animation utilities for Rust-Glass Explorer.

use egui::{Color32, Pos2, Rect, Vec2};

/// Damped harmonic oscillator spring for snappy, organic UI motion.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring {
    pub fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            stiffness,
            damping,
        }
    }

    /// Snappy UI spring (tabs, selection pills, hover).
    pub fn snappy(initial: f32) -> Self {
        Self::new(initial, 380.0, 28.0)
    }

    /// Smooth drawer/panel spring.
    pub fn smooth(initial: f32) -> Self {
        Self::new(initial, 240.0, 24.0)
    }

    /// Bouncy spring for dock icons & playful micro-interactions.
    pub fn bouncy(initial: f32) -> Self {
        Self::new(initial, 320.0, 18.0)
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn nudge(&mut self, impulse: f32) {
        self.velocity += impulse;
    }

    /// Advance the spring by `dt` seconds (sub-stepped for stability).
    /// Returns `true` if still animating.
    pub fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 {
            return !self.is_settled();
        }
        let substeps = 2;
        let sub_dt = dt / substeps as f32;
        for _ in 0..substeps {
            let force = -self.stiffness * (self.value - self.target);
            let damp = -self.damping * self.velocity;
            let accel = force + damp;
            self.velocity += accel * sub_dt;
            self.value += self.velocity * sub_dt;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < 0.001 && self.velocity.abs() < 0.005
    }
}

/// 2D spring for smooth floating selection indicators and icon positions.
#[derive(Debug, Clone, Copy)]
pub struct Spring2D {
    pub x: Spring,
    pub y: Spring,
}

impl Spring2D {
    pub fn snappy(pos: Pos2) -> Self {
        Self {
            x: Spring::snappy(pos.x),
            y: Spring::snappy(pos.y),
        }
    }

    pub fn set_target(&mut self, pos: Pos2) {
        self.x.set_target(pos.x);
        self.y.set_target(pos.y);
    }

    pub fn snap(&mut self, pos: Pos2) {
        self.x.snap(pos.x);
        self.y.snap(pos.y);
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let ax = self.x.step(dt);
        let ay = self.y.step(dt);
        ax || ay
    }

    pub fn pos(&self) -> Pos2 {
        Pos2::new(self.x.value, self.y.value)
    }
}

/// Spring-animated rectangle for gliding selection/tab indicator pills.
#[derive(Debug, Clone, Copy)]
pub struct SpringRect {
    pub x: Spring,
    pub y: Spring,
    pub w: Spring,
    pub h: Spring,
    pub initialized: bool,
}

impl SpringRect {
    pub fn new() -> Self {
        Self {
            x: Spring::snappy(0.0),
            y: Spring::snappy(0.0),
            w: Spring::snappy(0.0),
            h: Spring::snappy(0.0),
            initialized: false,
        }
    }

    pub fn set_target(&mut self, rect: Rect) {
        if !self.initialized {
            self.snap(rect);
            return;
        }
        self.x.set_target(rect.min.x);
        self.y.set_target(rect.min.y);
        self.w.set_target(rect.width());
        self.h.set_target(rect.height());
    }

    pub fn snap(&mut self, rect: Rect) {
        self.x.snap(rect.min.x);
        self.y.snap(rect.min.y);
        self.w.snap(rect.width());
        self.h.snap(rect.height());
        self.initialized = true;
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if !self.initialized {
            return false;
        }
        let a = self.x.step(dt);
        let b = self.y.step(dt);
        let c = self.w.step(dt);
        let d = self.h.step(dt);
        a || b || c || d
    }

    pub fn rect(&self) -> Rect {
        Rect::from_min_size(
            Pos2::new(self.x.value, self.y.value),
            Vec2::new(self.w.value.max(0.0), self.h.value.max(0.0)),
        )
    }
}

impl Default for SpringRect {
    fn default() -> Self {
        Self::new()
    }
}

/// Frame-rate independent exponential decay toward `target`.
#[inline]
pub fn exp_decay(current: f32, target: f32, speed: f32, dt: f32) -> f32 {
    let t = 1.0 - (-speed * dt.clamp(0.0, 0.1)).exp();
    current + (target - current) * t
}

/// Smooth color interpolation.
#[inline]
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
        (a.a() as f32 + (b.a() as f32 - a.a() as f32) * t).round() as u8,
    )
}

/// Ease-out cubic curve for staggered entrance animations.
#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Computes per-item entrance progress `[0.0, 1.0]` for staggered list/grid reveals.
#[inline]
pub fn stagger_progress(elapsed: f32, index: usize, stride_sec: f32, duration_sec: f32) -> f32 {
    let delay = (index.min(18) as f32) * stride_sec;
    let raw = ((elapsed - delay) / duration_sec).clamp(0.0, 1.0);
    ease_out_cubic(raw)
}
