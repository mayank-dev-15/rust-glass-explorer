#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod animations;
mod app;
mod archive;
mod config;
mod desktop_widgets;
mod disk_cleaner;
mod dynamic_island;
mod fs_engine;
mod fs_watcher;
mod glass_theme;
mod icons;
mod index_search;
mod preview;
mod search;
mod shell_dock;
mod task_manager;
mod win_icons;
mod win_ops;
mod win_shell;

use app::{GlassExplorerApp, StartupOptions, SuiteMode};
use eframe::egui;

fn parse_cli_args() -> Option<StartupOptions> {
    let mut opts = StartupOptions::default();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--shell" | "--desktop" => {
                opts.mode = SuiteMode::Desktop;
                opts.start_desktop_shell = true;
            }
            "--tasks" | "--task-manager" => {
                opts.mode = SuiteMode::Tasks;
            }
            "--cleaner" | "--disk-cleaner" => {
                opts.mode = SuiteMode::Cleaner;
            }
            "--launchpad" | "--apps" => {
                opts.mode = SuiteMode::Launchpad;
            }
            "--dock" => {
                opts.start_standalone_dock = true;
            }
            "--help" | "-h" => {
                println!(
                    "Rust-Glass Suite — Windows Shell Replacement & Explorer\n\n\
                     USAGE:\n  \
                       rust-glass-explorer [OPTIONS]\n\n\
                     OPTIONS:\n  \
                       --shell, --desktop      Start in full Desktop Shell mode\n  \
                       --tasks                 Start in Task Manager mode\n  \
                       --cleaner               Start in Disk Cleaner mode\n  \
                       --launchpad             Start in Launchpad app grid mode\n  \
                       --dock                  Start as Standalone Floating Glass Dock\n  \
                       -h, --help              Print this help text and exit\n"
                );
                return None;
            }
            _ => {}
        }
    }
    Some(opts)
}

fn main() -> eframe::Result<()> {
    let Some(startup) = parse_cli_args() else {
        return Ok(());
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("RustShell")
        .with_transparent(startup.start_desktop_shell || startup.start_standalone_dock)
        .with_inner_size([1100.0, 660.0])
        .with_min_inner_size([720.0, 440.0]);

    if startup.start_desktop_shell {
        viewport = viewport.with_decorations(false).with_maximized(true);
    } else if startup.start_standalone_dock {
        viewport = viewport
            .with_decorations(false)
            .with_inner_size([840.0, 84.0]);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Rust-Glass Suite",
        options,
        Box::new(move |cc| Ok(Box::new(GlassExplorerApp::new_with_options(cc, startup)))),
    )
}
