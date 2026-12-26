//! Real Windows Shell integration: `EnumWindows` running-window taskbar & Start Menu indexer.

use std::path::PathBuf;

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindowVisible,
    PostMessageW, SetForegroundWindow, ShowWindow, GWL_EXSTYLE, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    WM_CLOSE, WS_EX_TOOLWINDOW,
};

#[derive(Debug, Clone)]
pub struct RunningWindow {
    pub hwnd: isize,
    pub title: String,
    pub minimized: bool,
}

#[derive(Debug, Clone)]
pub struct StartMenuApp {
    pub name: String,
    pub path: PathBuf,
}

/// Enumerates visible top-level application windows (excluding tool windows and empty titles).
pub fn enumerate_running_windows(exclude_title: &str) -> Vec<RunningWindow> {
    struct Ctx<'a> {
        list: Vec<RunningWindow>,
        exclude: &'a str,
    }

    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam as *mut Ctx);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW) != 0 {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]);
        if title == ctx.exclude || title == "Program Manager" || title == "Windows Input Experience" {
            return 1;
        }
        let minimized = IsIconic(hwnd) != 0;
        ctx.list.push(RunningWindow {
            hwnd: hwnd as isize,
            title,
            minimized,
        });
        1
    }

    let mut ctx = Ctx {
        list: Vec::new(),
        exclude: exclude_title,
    };
    unsafe {
        EnumWindows(Some(callback), &mut ctx as *mut Ctx as LPARAM);
    }
    ctx.list
}

pub fn toggle_focus_window(hwnd: isize, currently_minimized: bool) {
    let h = hwnd as HWND;
    unsafe {
        if currently_minimized {
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        } else {
            ShowWindow(h, SW_SHOW);
            SetForegroundWindow(h);
        }
    }
}

pub fn minimize_window(hwnd: isize) {
    unsafe {
        ShowWindow(hwnd as HWND, SW_MINIMIZE);
    }
}

pub fn close_window(hwnd: isize) {
    unsafe {
        PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0);
    }
}

/// Indexes Start Menu shortcuts (`.lnk` / `.url`) from system and user Start Menu folders.
pub fn index_start_menu_apps() -> Vec<StartMenuApp> {
    let mut roots = Vec::new();
    if let Ok(pd) = std::env::var("ProgramData") {
        roots.push(PathBuf::from(pd).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        roots.push(PathBuf::from(ad).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }

    let mut apps = Vec::new();
    for root in roots {
        collect_shortcuts(&root, 0, &mut apps);
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    apps
}

fn collect_shortcuts(dir: &PathBuf, depth: usize, out: &mut Vec<StartMenuApp>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_shortcuts(&p, depth + 1, out);
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            if ext.eq_ignore_ascii_case("lnk") || ext.eq_ignore_ascii_case("url") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    let lower = stem.to_lowercase();
                    if !lower.contains("uninstall") && !lower.contains("readme") {
                        out.push(StartMenuApp {
                            name: stem.to_string(),
                            path: p,
                        });
                    }
                }
            }
        }
    }
}
