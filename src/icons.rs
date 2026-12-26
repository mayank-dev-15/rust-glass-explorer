//! Crisp 1.25px monochrome Fluent/WinRust vector icons drawn with `egui::Painter`.
//! Zero Unicode emoji tofu boxes anywhere in the UI.

use egui::{Color32, Pos2, Rect, Stroke, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Back,
    Forward,
    Up,
    Refresh,
    ChevronRight,
    ChevronDown,
    ChevronUp,
    Plus,
    Close,
    More,
    Search,
    Cut,
    Copy,
    Paste,
    Rename,
    Trash,
    Terminal,
    Info,
    Shield,
    Folder,
    FolderNew,
    File,
    Archive,
    Home,
    Desktop,
    Downloads,
    Documents,
    Pictures,
    Music,
    Videos,
    Recent,
    RecycleBin,
    ThisPc,
    Drive,
    Bookmark,
    Sidebar,
    ListView,
    GridView,
    Preview,
    DualPane,
    Undo,
    Redo,
    Tasks,
    Cleaner,
    Apps,
    Settings,
    Start,
    Play,
    Pause,
    Prev,
    Next,
    Volume,
    Mute,
    Power,
    Lock,
    Check,
    Cpu,
    Memory,
    Clock,
    Hash,
}

fn s(color: Color32, w: f32) -> Stroke {
    Stroke::new(w, color)
}

/// Draws `icon` centered inside `rect` using crisp monochrome vector geometry.
pub fn draw_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let size = rect.width().min(rect.height()).clamp(10.0_f32, 28.0_f32);
    let c = rect.center();
    let r = size * 0.36_f32;
    let w = (size / 14.0_f32).clamp(1.1_f32, 1.8_f32);
    let st = s(color, w);

    let pt = |x: f32, y: f32| Pos2::new(c.x + x * r, c.y + y * r);

    match icon {
        Icon::Back => {
            painter.line_segment([pt(-0.85, 0.0), pt(0.85, 0.0)], st);
            painter.line_segment([pt(-0.85, 0.0), pt(-0.15, -0.7)], st);
            painter.line_segment([pt(-0.85, 0.0), pt(-0.15, 0.7)], st);
        }
        Icon::Forward => {
            painter.line_segment([pt(-0.85, 0.0), pt(0.85, 0.0)], st);
            painter.line_segment([pt(0.85, 0.0), pt(0.15, -0.7)], st);
            painter.line_segment([pt(0.85, 0.0), pt(0.15, 0.7)], st);
        }
        Icon::Up => {
            painter.line_segment([pt(0.0, -0.85), pt(0.0, 0.85)], st);
            painter.line_segment([pt(0.0, -0.85), pt(-0.7, -0.15)], st);
            painter.line_segment([pt(0.0, -0.85), pt(0.7, -0.15)], st);
        }
        Icon::Refresh => {
            let n = 14;
            let mut pts = Vec::with_capacity(n);
            for i in 0..n {
                let a = -0.3 + (i as f32 / (n - 1) as f32) * 5.1;
                pts.push(pt(a.cos() * 0.82, a.sin() * 0.82));
            }
            painter.add(egui::Shape::line(pts, st));
            // Arrow head
            let tip = pt(0.82 * (-0.3_f32).cos(), 0.82 * (-0.3_f32).sin());
            painter.line_segment([tip, Pos2::new(tip.x - r * 0.45, tip.y - r * 0.1)], st);
            painter.line_segment([tip, Pos2::new(tip.x + r * 0.05, tip.y - r * 0.5)], st);
        }
        Icon::ChevronRight => {
            painter.line_segment([pt(-0.3, -0.55), pt(0.35, 0.0)], st);
            painter.line_segment([pt(0.35, 0.0), pt(-0.3, 0.55)], st);
        }
        Icon::ChevronDown => {
            painter.line_segment([pt(-0.55, -0.25), pt(0.0, 0.35)], st);
            painter.line_segment([pt(0.0, 0.35), pt(0.55, -0.25)], st);
        }
        Icon::ChevronUp => {
            painter.line_segment([pt(-0.55, 0.25), pt(0.0, -0.35)], st);
            painter.line_segment([pt(0.0, -0.35), pt(0.55, 0.25)], st);
        }
        Icon::Plus => {
            painter.line_segment([pt(-0.75, 0.0), pt(0.75, 0.0)], st);
            painter.line_segment([pt(0.0, -0.75), pt(0.0, 0.75)], st);
        }
        Icon::Close => {
            painter.line_segment([pt(-0.62, -0.62), pt(0.62, 0.62)], st);
            painter.line_segment([pt(0.62, -0.62), pt(-0.62, 0.62)], st);
        }
        Icon::More => {
            for x in [-0.75_f32, 0.0, 0.75] {
                painter.circle_filled(pt(x, 0.0), (w * 0.95).max(1.3), color);
            }
        }
        Icon::Search => {
            painter.circle_stroke(pt(-0.18, -0.18), r * 0.62, st);
            painter.line_segment([pt(0.28, 0.28), pt(0.85, 0.85)], st);
        }
        Icon::Cut => {
            painter.circle_stroke(pt(-0.52, -0.52), r * 0.30, st);
            painter.circle_stroke(pt(-0.52, 0.52), r * 0.30, st);
            painter.line_segment([pt(-0.28, -0.35), pt(0.82, 0.65)], st);
            painter.line_segment([pt(-0.28, 0.35), pt(0.82, -0.65)], st);
        }
        Icon::Copy => {
            let back = Rect::from_min_max(pt(-0.4, -0.82), pt(0.75, 0.38));
            let front = Rect::from_min_max(pt(-0.75, -0.38), pt(0.42, 0.82));
            painter.rect_stroke(back, 1.5, st, egui::StrokeKind::Inside);
            painter.rect_filled(front, 1.5, Color32::from_rgb(27, 27, 31));
            painter.rect_stroke(front, 1.5, st, egui::StrokeKind::Inside);
        }
        Icon::Paste => {
            let board = Rect::from_min_max(pt(-0.65, -0.58), pt(0.65, 0.88));
            painter.rect_stroke(board, 1.5, st, egui::StrokeKind::Inside);
            let clip = Rect::from_min_max(pt(-0.32, -0.85), pt(0.32, -0.45));
            painter.rect_stroke(clip, 1.2, st, egui::StrokeKind::Inside);
            painter.line_segment([pt(-0.32, -0.05), pt(0.32, -0.05)], st);
            painter.line_segment([pt(-0.32, 0.32), pt(0.22, 0.32)], st);
        }
        Icon::Rename => {
            let box_r = Rect::from_min_max(pt(-0.85, -0.42), pt(0.85, 0.42));
            painter.rect_stroke(box_r, 1.5, st, egui::StrokeKind::Inside);
            painter.line_segment([pt(0.28, -0.78), pt(0.28, 0.78)], st);
            painter.line_segment([pt(0.08, -0.78), pt(0.48, -0.78)], st);
            painter.line_segment([pt(0.08, 0.78), pt(0.48, 0.78)], st);
        }
        Icon::Trash | Icon::RecycleBin => {
            painter.line_segment([pt(-0.78, -0.52), pt(0.78, -0.52)], st);
            painter.line_segment([pt(-0.30, -0.82), pt(0.30, -0.82)], st);
            painter.line_segment([pt(-0.30, -0.82), pt(-0.30, -0.52)], st);
            painter.line_segment([pt(0.30, -0.82), pt(0.30, -0.52)], st);
            let body = Rect::from_min_max(pt(-0.56, -0.52), pt(0.56, 0.85));
            painter.rect_stroke(body, 1.5, st, egui::StrokeKind::Inside);
            painter.line_segment([pt(-0.20, -0.22), pt(-0.20, 0.56)], st);
            painter.line_segment([pt(0.20, -0.22), pt(0.20, 0.56)], st);
        }
        Icon::Terminal => {
            let box_r = Rect::from_min_max(pt(-0.88, -0.70), pt(0.88, 0.70));
            painter.rect_stroke(box_r, 2.0, st, egui::StrokeKind::Inside);
            painter.line_segment([pt(-0.52, -0.28), pt(-0.18, 0.0)], st);
            painter.line_segment([pt(-0.18, 0.0), pt(-0.52, 0.28)], st);
            painter.line_segment([pt(0.0, 0.28), pt(0.45, 0.28)], st);
        }
        Icon::Info => {
            painter.circle_stroke(c, r * 0.88, st);
            painter.circle_filled(pt(0.0, -0.40), w * 0.85, color);
            painter.line_segment([pt(0.0, -0.05), pt(0.0, 0.48)], st);
        }
        Icon::Shield => {
            let pts = vec![
                pt(0.0, -0.88),
                pt(0.75, -0.56),
                pt(0.68, 0.16),
                pt(0.0, 0.88),
                pt(-0.68, 0.16),
                pt(-0.75, -0.56),
                pt(0.0, -0.88),
            ];
            painter.add(egui::Shape::line(pts, st));
        }
        Icon::Folder | Icon::FolderNew => {
            let pts = vec![
                pt(-0.90, -0.48),
                pt(-0.90, -0.72),
                pt(-0.22, -0.72),
                pt(-0.02, -0.45),
                pt(0.90, -0.45),
                pt(0.90, 0.72),
                pt(-0.90, 0.72),
                pt(-0.90, -0.48),
            ];
            painter.add(egui::Shape::line(pts, st));
            if icon == Icon::FolderNew {
                painter.line_segment([pt(0.0, -0.15), pt(0.0, 0.42)], st);
                painter.line_segment([pt(-0.28, 0.14), pt(0.28, 0.14)], st);
            }
        }
        Icon::File => {
            let pts = vec![
                pt(-0.62, -0.85),
                pt(0.20, -0.85),
                pt(0.62, -0.42),
                pt(0.62, 0.85),
                pt(-0.62, 0.85),
                pt(-0.62, -0.85),
            ];
            painter.add(egui::Shape::line(pts, st));
            painter.line_segment([pt(0.20, -0.85), pt(0.20, -0.42)], st);
            painter.line_segment([pt(0.20, -0.42), pt(0.62, -0.42)], st);
        }
        Icon::Archive => {
            let box_r = Rect::from_min_max(pt(-0.80, -0.72), pt(0.80, 0.72));
            painter.rect_stroke(box_r, 1.5, st, egui::StrokeKind::Inside);
            painter.line_segment([pt(0.0, -0.72), pt(0.0, 0.72)], st);
            for y in [-0.42_f32, -0.10, 0.22] {
                painter.line_segment([pt(-0.22, y), pt(0.22, y)], st);
            }
        }
        Icon::Home => {
            painter.line_segment([pt(-0.90, -0.02), pt(0.0, -0.82)], st);
            painter.line_segment([pt(0.0, -0.82), pt(0.90, -0.02)], st);
            let pts = vec![
                pt(-0.64, -0.10),
                pt(-0.64, 0.78),
                pt(-0.18, 0.78),
                pt(-0.18, 0.24),
                pt(0.18, 0.24),
                pt(0.18, 0.78),
                pt(0.64, 0.78),
                pt(0.64, -0.10),
            ];
            painter.add(egui::Shape::line(pts, st));
        }
        Icon::Desktop => {
            let mon = Rect::from_min_max(pt(-0.88, -0.68), pt(0.88, 0.42));
            painter.rect_stroke(mon, 2.0, st, egui::StrokeKind::Inside);
            painter.line_segment([pt(0.0, 0.42), pt(0.0, 0.76)], st);
            painter.line_segment([pt(-0.42, 0.76), pt(0.42, 0.76)], st);
        }
        Icon::Downloads => {
            painter.line_segment([pt(0.0, -0.82), pt(0.0, 0.35)], st);
            painter.line_segment([pt(-0.42, -0.05), pt(0.0, 0.35)], st);
            painter.line_segment([pt(0.42, -0.05), pt(0.0, 0.35)], st);
            painter.line_segment([pt(-0.78, 0.72), pt(0.78, 0.72)], st);
        }
        Icon::Documents => {
            let box_r = Rect::from_min_max(pt(-0.62, -0.82), pt(0.62, 0.82));
            painter.rect_stroke(box_r, 1.5, st, egui::StrokeKind::Inside);
            for y in [-0.36_f32, 0.0, 0.36] {
                painter.line_segment([pt(-0.34, y), pt(0.34, y)], st);
            }
        }
        Icon::Pictures => {
            let box_r = Rect::from_min_max(pt(-0.86, -0.66), pt(0.86, 0.66));
            painter.rect_stroke(box_r, 1.5, st, egui::StrokeKind::Inside);
            painter.circle_stroke(pt(-0.40, -0.22), r * 0.16, st);
            painter.line_segment([pt(-0.75, 0.48), pt(-0.12, -0.05)], st);
            painter.line_segment([pt(-0.12, -0.05), pt(0.22, 0.25)], st);
            painter.line_segment([pt(0.22, 0.25), pt(0.55, -0.10)], st);
            painter.line_segment([pt(0.55, -0.10), pt(0.82, 0.48)], st);
        }
        Icon::Music => {
            painter.line_segment([pt(-0.22, 0.55), pt(-0.22, -0.75)], st);
            painter.line_segment([pt(0.58, 0.35), pt(0.58, -0.88)], st);
            painter.line_segment([pt(-0.22, -0.75), pt(0.58, -0.88)], st);
            painter.circle_stroke(pt(-0.45, 0.58), r * 0.24, st);
            painter.circle_stroke(pt(0.35, 0.38), r * 0.24, st);
        }
        Icon::Videos => {
            let box_r = Rect::from_min_max(pt(-0.88, -0.58), pt(0.38, 0.58));
            painter.rect_stroke(box_r, 1.5, st, egui::StrokeKind::Inside);
            let pts = vec![pt(0.38, -0.20), pt(0.88, -0.48), pt(0.88, 0.48), pt(0.38, 0.20)];
            painter.add(egui::Shape::line(pts, st));
        }
        Icon::Recent | Icon::Clock => {
            painter.circle_stroke(c, r * 0.86, st);
            painter.line_segment([pt(0.0, -0.48), pt(0.0, 0.0)], st);
            painter.line_segment([pt(0.0, 0.0), pt(0.38, 0.24)], st);
        }
        Icon::ThisPc => {
            let mon = Rect::from_min_max(pt(-0.85, -0.72), pt(0.85, 0.32));
            painter.rect_stroke(mon, 1.5, st, egui::StrokeKind::Inside);
            let base = Rect::from_min_max(pt(-0.92, 0.52), pt(0.92, 0.78));
            painter.rect_stroke(base, 1.0, st, egui::StrokeKind::Inside);
        }
        Icon::Drive => {
            let box_r = Rect::from_min_max(pt(-0.88, -0.48), pt(0.88, 0.48));
            painter.rect_stroke(box_r, 2.0, st, egui::StrokeKind::Inside);
            painter.circle_filled(pt(0.55, 0.0), w * 0.85, color);
            painter.line_segment([pt(-0.60, 0.0), pt(0.10, 0.0)], st);
        }
        Icon::Bookmark => {
            let pts = vec![
                pt(-0.54, -0.82),
                pt(0.54, -0.82),
                pt(0.54, 0.82),
                pt(0.0, 0.36),
                pt(-0.54, 0.82),
                pt(-0.54, -0.82),
            ];
            painter.add(egui::Shape::line(pts, st));
        }
        Icon::Sidebar => {
            let box_r = Rect::from_min_max(pt(-0.86, -0.68), pt(0.86, 0.68));
            painter.rect_stroke(box_r, 1.5, st, egui::StrokeKind::Inside);
            painter.line_segment([pt(-0.30, -0.68), pt(-0.30, 0.68)], st);
        }
        Icon::ListView => {
            for y in [-0.52_f32, 0.0, 0.52] {
                painter.line_segment([pt(-0.78, y), pt(0.78, y)], st);
            }
        }
        Icon::GridView | Icon::Apps => {
            for x in [-0.78_f32, 0.14] {
                for y in [-0.78_f32, 0.14] {
                    let tile = Rect::from_min_size(pt(x, y), Vec2::splat(r * 0.64));
                    painter.rect_stroke(tile, 1.2, st, egui::StrokeKind::Inside);
                }
            }
        }
        Icon::Preview => {
            let box_r = Rect::from_min_max(pt(-0.86, -0.68), pt(0.86, 0.68));
            painter.rect_stroke(box_r, 1.5, st, egui::StrokeKind::Inside);
            painter.line_segment([pt(0.24, -0.68), pt(0.24, 0.68)], st);
        }
        Icon::DualPane => {
            let box_r = Rect::from_min_max(pt(-0.86, -0.68), pt(0.86, 0.68));
            painter.rect_stroke(box_r, 1.5, st, egui::StrokeKind::Inside);
            painter.line_segment([pt(0.0, -0.68), pt(0.0, 0.68)], st);
        }
        Icon::Undo => {
            painter.line_segment([pt(-0.75, -0.20), pt(0.35, -0.20)], st);
            painter.line_segment([pt(-0.75, -0.20), pt(-0.30, -0.62)], st);
            painter.line_segment([pt(-0.75, -0.20), pt(-0.30, 0.22)], st);
            painter.line_segment([pt(0.35, -0.20), pt(0.75, 0.18)], st);
            painter.line_segment([pt(0.75, 0.18), pt(0.35, 0.56)], st);
        }
        Icon::Redo => {
            painter.line_segment([pt(0.75, -0.20), pt(-0.35, -0.20)], st);
            painter.line_segment([pt(0.75, -0.20), pt(0.30, -0.62)], st);
            painter.line_segment([pt(0.75, -0.20), pt(0.30, 0.22)], st);
            painter.line_segment([pt(-0.35, -0.20), pt(-0.75, 0.18)], st);
            painter.line_segment([pt(-0.75, 0.18), pt(-0.35, 0.56)], st);
        }
        Icon::Tasks => {
            let pts = vec![
                pt(-0.88, 0.12),
                pt(-0.42, 0.12),
                pt(-0.18, -0.62),
                pt(0.18, 0.62),
                pt(0.42, -0.18),
                pt(0.60, 0.12),
                pt(0.88, 0.12),
            ];
            painter.add(egui::Shape::line(pts, st));
        }
        Icon::Cleaner => {
            painter.line_segment([pt(-0.62, 0.65), pt(0.62, -0.65)], st);
            let pts = vec![pt(-0.78, 0.25), pt(-0.25, 0.78), pt(0.15, 0.42), pt(-0.42, -0.15)];
            painter.add(egui::Shape::line(pts, st));
        }
        Icon::Settings => {
            painter.circle_stroke(c, r * 0.42, st);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                painter.line_segment(
                    [pt(a.cos() * 0.56, a.sin() * 0.56), pt(a.cos() * 0.88, a.sin() * 0.88)],
                    st,
                );
            }
        }
        Icon::Start => {
            for x in [-0.74_f32, 0.10] {
                for y in [-0.74_f32, 0.10] {
                    let sq = Rect::from_min_size(pt(x, y), Vec2::splat(r * 0.64));
                    painter.rect_filled(sq, 1.0, color);
                }
            }
        }
        Icon::Play => {
            let pts = vec![pt(-0.42, -0.68), pt(0.68, 0.0), pt(-0.42, 0.68)];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Pause => {
            painter.rect_filled(Rect::from_min_max(pt(-0.56, -0.68), pt(-0.14, 0.68)), 1.0, color);
            painter.rect_filled(Rect::from_min_max(pt(0.14, -0.68), pt(0.56, 0.68)), 1.0, color);
        }
        Icon::Prev => {
            painter.line_segment([pt(-0.62, -0.60), pt(-0.62, 0.60)], st);
            let pts = vec![pt(0.62, -0.60), pt(-0.32, 0.0), pt(0.62, 0.60)];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Next => {
            painter.line_segment([pt(0.62, -0.60), pt(0.62, 0.60)], st);
            let pts = vec![pt(-0.62, -0.60), pt(0.32, 0.0), pt(-0.62, 0.60)];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Volume | Icon::Mute => {
            let pts = vec![pt(-0.72, -0.26), pt(-0.32, -0.26), pt(0.12, -0.68), pt(0.12, 0.68), pt(-0.32, 0.26), pt(-0.72, 0.26)];
            painter.add(egui::Shape::line(pts, st));
            if icon == Icon::Mute {
                painter.line_segment([pt(0.36, -0.28), pt(0.84, 0.28)], st);
                painter.line_segment([pt(0.84, -0.28), pt(0.36, 0.28)], st);
            } else {
                painter.line_segment([pt(0.42, -0.25), pt(0.42, 0.25)], st);
                painter.line_segment([pt(0.72, -0.48), pt(0.72, 0.48)], st);
            }
        }
        Icon::Power => {
            let n = 14;
            let mut pts = Vec::with_capacity(n);
            for i in 0..n {
                let a = -1.0 + (i as f32 / (n - 1) as f32) * 5.1;
                pts.push(pt(a.cos() * 0.72, a.sin() * 0.72));
            }
            painter.add(egui::Shape::line(pts, st));
            painter.line_segment([pt(0.0, -0.88), pt(0.0, -0.08)], st);
        }
        Icon::Lock => {
            let body = Rect::from_min_max(pt(-0.65, -0.08), pt(0.65, 0.80));
            painter.rect_stroke(body, 1.5, st, egui::StrokeKind::Inside);
            painter.line_segment([pt(-0.38, -0.08), pt(-0.38, -0.58)], st);
            painter.line_segment([pt(0.38, -0.08), pt(0.38, -0.58)], st);
            painter.line_segment([pt(-0.38, -0.58), pt(0.38, -0.58)], st);
        }
        Icon::Check => {
            painter.line_segment([pt(-0.68, 0.05), pt(-0.18, 0.55)], st);
            painter.line_segment([pt(-0.18, 0.55), pt(0.72, -0.52)], st);
        }
        Icon::Cpu => {
            let core = Rect::from_min_max(pt(-0.55, -0.55), pt(0.55, 0.55));
            painter.rect_stroke(core, 1.2, st, egui::StrokeKind::Inside);
            for p in [-0.28_f32, 0.28] {
                painter.line_segment([pt(p, -0.88), pt(p, -0.55)], st);
                painter.line_segment([pt(p, 0.55), pt(p, 0.88)], st);
                painter.line_segment([pt(-0.88, p), pt(-0.55, p)], st);
                painter.line_segment([pt(0.55, p), pt(0.88, p)], st);
            }
        }
        Icon::Memory => {
            let stick = Rect::from_min_max(pt(-0.88, -0.45), pt(0.88, 0.25));
            painter.rect_stroke(stick, 1.2, st, egui::StrokeKind::Inside);
            for p in [-0.55_f32, -0.18, 0.18, 0.55] {
                painter.line_segment([pt(p, 0.25), pt(p, 0.62)], st);
            }
        }
        Icon::Hash => {
            painter.line_segment([pt(-0.68, -0.26), pt(0.68, -0.26)], st);
            painter.line_segment([pt(-0.68, 0.26), pt(0.68, 0.26)], st);
            painter.line_segment([pt(-0.22, -0.78), pt(-0.38, 0.78)], st);
            painter.line_segment([pt(0.38, -0.78), pt(0.22, 0.78)], st);
        }
    }
}

/// Interactive square icon button with subtle flat hover state (WinRust style).
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    let hovered = resp.hovered();
    let enabled = ui.is_enabled();

    if active {
        ui.painter().rect_filled(
            rect,
            5,
            Color32::from_rgb(30, 40, 56),
        );
    } else if hovered && enabled {
        ui.painter().rect_filled(
            rect,
            5,
            Color32::from_rgb(38, 38, 44),
        );
    }

    let col = if !enabled {
        Color32::from_rgb(82, 86, 96)
    } else if active {
        Color32::from_rgb(96, 165, 250)
    } else if hovered {
        Color32::from_rgb(236, 238, 242)
    } else {
        Color32::from_rgb(176, 182, 194)
    };

    draw_icon(ui.painter(), rect.shrink(size * 0.22), icon, col);
    resp.on_hover_text(tooltip)
}

/// Icon + label toolbar button (e.g. `+ New`).
pub fn icon_label_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    active: bool,
    height: f32,
) -> egui::Response {
    let font = egui::FontId::proportional(12.5_f32);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, Color32::WHITE);
    let width = galley.size().x + 30.0_f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
    let hovered = resp.hovered();

    if active {
        ui.painter().rect_filled(
            rect,
            5,
            Color32::from_rgb(30, 40, 56),
        );
    } else if hovered {
        ui.painter().rect_filled(
            rect,
            5,
            Color32::from_rgb(38, 38, 44),
        );
    }

    let fg = if active {
        Color32::from_rgb(147, 197, 253)
    } else if hovered {
        Color32::from_rgb(240, 242, 246)
    } else {
        Color32::from_rgb(210, 214, 222)
    };

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.min.x + 13.0, rect.center().y),
        Vec2::splat(14.0),
    );
    draw_icon(ui.painter(), icon_rect, icon, fg);
    ui.painter().galley(
        Pos2::new(rect.min.x + 24.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    resp
}
