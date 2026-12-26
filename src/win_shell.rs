//! Real Windows Shell integration: `EnumWindows` running-window taskbar, Start Menu indexer,
//! and read-only Winlogon shell inspection.

use std::path::PathBuf;

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindowVisible,
    PostMessageW, SetForegroundWindow, ShowWindow, GWL_EXSTYLE, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    WM_CLOSE, WS_EX_TOOLWINDOW,
};

#[derive(Debug, Clone)]
pub struct WinlogonShellStatus {
    pub hkcu_shell: Option<String>,
    pub hklm_shell: Option<String>,
    pub current_exe: PathBuf,
    pub exe_exists: bool,
}

impl WinlogonShellStatus {
    pub fn effective_shell(&self) -> &str {
        self.hkcu_shell
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(self.hklm_shell.as_deref())
            .unwrap_or("explorer.exe")
    }

    pub fn is_custom_shell(&self) -> bool {
        !self.effective_shell().eq_ignore_ascii_case("explorer.exe")
    }
}

/// Reads the current Winlogon `Shell` registry values (READ-ONLY — never modifies registry).
pub fn read_winlogon_shell_status() -> WinlogonShellStatus {
    let current_exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("rust-glass-explorer.exe"));
    let exe_exists = current_exe.exists();

    #[cfg(target_os = "windows")]
    let (hkcu_shell, hklm_shell) = (
        read_reg_sz_hkcu(r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "Shell"),
        read_reg_sz_hklm(r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "Shell"),
    );

    #[cfg(not(target_os = "windows"))]
    let (hkcu_shell, hklm_shell) = (None, None);

    WinlogonShellStatus {
        hkcu_shell,
        hklm_shell,
        current_exe,
        exe_exists,
    }
}

#[cfg(target_os = "windows")]
fn read_reg_sz(root: windows_sys::Win32::System::Registry::HKEY, subkey: &str, value_name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, KEY_READ, REG_EXPAND_SZ, REG_SZ,
    };

    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val_w: Vec<u16> = value_name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut hkey: HKEY = std::ptr::null_mut();

    unsafe {
        if RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut reg_type: u32 = 0;
        let mut byte_len: u32 = 0;
        let rc_size = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut byte_len,
        );
        if rc_size != 0 || byte_len == 0 || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ) {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
        let rc_data = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        );
        RegCloseKey(hkey);
        if rc_data != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

#[cfg(target_os = "windows")]
fn read_reg_sz_hkcu(subkey: &str, value_name: &str) -> Option<String> {
    read_reg_sz(
        windows_sys::Win32::System::Registry::HKEY_CURRENT_USER,
        subkey,
        value_name,
    )
}

#[cfg(target_os = "windows")]
fn read_reg_sz_hklm(subkey: &str, value_name: &str) -> Option<String> {
    read_reg_sz(
        windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE,
        subkey,
        value_name,
    )
}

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
