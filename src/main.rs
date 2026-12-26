#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod animations;
mod app;
mod config;
mod fs_engine;
mod fs_watcher;
mod glass_theme;
mod preview;
mod search;
mod shell_dock;
mod win_icons;
mod win_shell;

use app::GlassExplorerApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Rust-Glass Explorer")
            .with_transparent(true)
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([480.0, 80.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Rust-Glass Explorer",
        options,
        Box::new(|cc| Ok(Box::new(GlassExplorerApp::new(cc)))),
    )
}
