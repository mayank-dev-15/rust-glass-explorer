use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::UI::Shell::{
    SHFileOperationW, ShellExecuteExW, ShellExecuteW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
    FOF_SILENT, FO_DELETE, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, SHFILEOPSTRUCTW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Clipboard operation kind for file copy/cut/paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardOp {
    Copy,
    Cut,
}

/// In-memory file clipboard for Copy / Cut / Paste across tabs and panes.
#[derive(Debug, Clone, Default)]
pub struct FileClipboard {
    pub op: Option<ClipboardOp>,
    pub paths: Vec<PathBuf>,
}

impl FileClipboard {
    pub fn is_empty(&self) -> bool {
        self.op.is_none() || self.paths.is_empty()
    }

    pub fn set(&mut self, op: ClipboardOp, paths: Vec<PathBuf>) {
        self.op = Some(op);
        self.paths = paths;
    }

    pub fn clear(&mut self) {
        self.op = None;
        self.paths.clear();
    }
}

pub type ActionResult = Result<String, String>;

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Opens a file or folder with the default Windows handler (`ShellExecuteW`).
pub fn open_item(path: &Path) -> ActionResult {
    let verb = to_wide_null("open");
    let file = to_wide_null(&path.to_string_lossy());
    let dir = path
        .parent()
        .map(|p| to_wide_null(&p.to_string_lossy()));
    let dir_ptr = dir.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());

    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            dir_ptr,
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) > 32 {
        Ok(format!("Opened {}", path.display()))
    } else {
        Err(format!("Failed to open {} (code {})", path.display(), res as isize))
    }
}

/// Opens the native Windows Properties dialog for a file or folder.
pub fn show_properties_dialog(path: &Path) -> ActionResult {
    let verb = to_wide_null("properties");
    let file = to_wide_null(&path.to_string_lossy());
    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_INVOKEIDLIST;
    sei.lpVerb = verb.as_ptr();
    sei.lpFile = file.as_ptr();
    sei.nShow = SW_SHOWNORMAL as i32;

    let ok = unsafe { ShellExecuteExW(&mut sei) };
    if ok != 0 {
        Ok(format!("Opened properties for {}", path.display()))
    } else {
        Err(format!("Failed to open properties for {}", path.display()))
    }
}

/// Opens the Windows "Open with..." dialog for a file.
pub fn open_with_dialog(path: &Path) -> ActionResult {
    let arg = format!("shell32.dll,OpenAs_RunDLL {}", path.to_string_lossy());
    Command::new("rundll32.exe")
        .arg(arg)
        .spawn()
        .map(|_| format!("Opened 'Open with' for {}", path.display()))
        .map_err(|e| format!("Failed to launch Open With: {e}"))
}

/// Opens Windows Terminal (or PowerShell fallback) at `dir`.
pub fn open_terminal(dir: &Path) -> ActionResult {
    let target = if dir.is_dir() {
        dir
    } else {
        dir.parent().unwrap_or(dir)
    };
    if Command::new("wt.exe")
        .arg("-d")
        .arg(target)
        .spawn()
        .is_ok()
    {
        return Ok(format!("Opened Windows Terminal at {}", target.display()));
    }

    Command::new("powershell.exe")
        .arg("-NoExit")
        .arg("-Command")
        .arg(format!(
            "Set-Location -LiteralPath '{}'",
            target.to_string_lossy().replace('\'', "''")
        ))
        .spawn()
        .map(|_| format!("Opened PowerShell at {}", target.display()))
        .map_err(|e| format!("Failed to open terminal: {e}"))
}

/// Reveals an item in standard Windows Explorer.
pub fn open_in_system_explorer(path: &Path) -> ActionResult {
    let mut cmd = Command::new("explorer.exe");
    if path.is_file() {
        cmd.arg(format!("/select,{}", path.to_string_lossy()));
    } else {
        cmd.arg(path);
    }
    cmd.spawn()
        .map(|_| format!("Revealed {}", path.display()))
        .map_err(|e| format!("Failed to open Explorer: {e}"))
}

/// Launches a pinned application from the Shell Dock.
pub fn launch_app(path: &str, args: &[String]) -> ActionResult {
    Command::new(path)
        .args(args)
        .spawn()
        .map(|_| format!("Launched {path}"))
        .map_err(|e| format!("Failed to launch {path}: {e}"))
}

/// Copies a path string to the Windows clipboard without flashing a console window.
pub fn copy_path_to_clipboard(path: &Path) -> ActionResult {
    use std::io::Write;
    let mut child = Command::new("clip.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start clip.exe: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(path.to_string_lossy().as_bytes())
            .map_err(|e| format!("Failed to write clipboard: {e}"))?;
    }
    let status = child.wait().map_err(|e| format!("clip.exe wait failed: {e}"))?;
    if status.success() {
        Ok(format!("Copied path: {}", path.display()))
    } else {
        Err("clip.exe returned non-zero status".to_string())
    }
}

/// Creates a new directory inside `parent`.
pub fn create_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Folder name cannot be empty".to_string());
    }
    let target = parent.join(clean);
    std::fs::create_dir(&target).map_err(|e| format!("Create folder failed: {e}"))?;
    Ok(target)
}

/// Creates a new empty file inside `parent`.
pub fn create_file(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("File name cannot be empty".to_string());
    }
    let target = parent.join(clean);
    if target.exists() {
        return Err(format!("{} already exists", target.display()));
    }
    std::fs::File::create(&target).map_err(|e| format!("Create file failed: {e}"))?;
    Ok(target)
}

/// Renames a file or directory within its parent directory.
pub fn rename_item(src: &Path, new_name: &str) -> Result<PathBuf, String> {
    let clean = new_name.trim();
    if clean.is_empty() {
        return Err("New name cannot be empty".to_string());
    }
    let parent = src
        .parent()
        .ok_or_else(|| "Cannot rename root path".to_string())?;
    let dst = parent.join(clean);
    if dst == src {
        return Ok(dst);
    }
    if dst.exists() {
        return Err(format!("{} already exists", dst.display()));
    }
    std::fs::rename(src, &dst).map_err(|e| format!("Rename failed: {e}"))?;
    Ok(dst)
}

/// Deletes files/folders either to the Windows Recycle Bin (`to_recycle_bin = true`) or permanently.
pub fn delete_items(paths: &[PathBuf], to_recycle_bin: bool) -> ActionResult {
    if paths.is_empty() {
        return Ok("Nothing to delete".to_string());
    }

    if to_recycle_bin {
        // SHFileOperationW expects a double-null-terminated list of null-terminated UTF-16 paths.
        let mut wide_list: Vec<u16> = Vec::new();
        for p in paths {
            wide_list.extend(p.to_string_lossy().encode_utf16());
            wide_list.push(0);
        }
        wide_list.push(0);

        let mut op = SHFILEOPSTRUCTW {
            hwnd: std::ptr::null_mut(),
            wFunc: FO_DELETE,
            pFrom: wide_list.as_ptr(),
            pTo: std::ptr::null(),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT) as u16,
            fAnyOperationsAborted: 0,
            hNameMappings: std::ptr::null_mut(),
            lpszProgressTitle: std::ptr::null(),
        };

        let rc = unsafe { SHFileOperationW(&mut op) };
        if rc == 0 {
            Ok(format!("Moved {} item(s) to Recycle Bin", paths.len()))
        } else {
            Err(format!("Recycle Bin delete failed (code {rc})"))
        }
    } else {
        for p in paths {
            if p.is_dir() {
                std::fs::remove_dir_all(p)
                    .map_err(|e| format!("Delete {} failed: {e}", p.display()))?;
            } else {
                std::fs::remove_file(p)
                    .map_err(|e| format!("Delete {} failed: {e}", p.display()))?;
            }
        }
        Ok(format!("Permanently deleted {} item(s)", paths.len()))
    }
}

fn unique_dest_path(dest_dir: &Path, file_name: &std::ffi::OsStr) -> PathBuf {
    let candidate = dest_dir.join(file_name);
    if !candidate.exists() {
        return candidate;
    }
    let name_path = Path::new(file_name);
    let stem = name_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_name.to_string_lossy().into_owned());
    let ext = name_path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();

    for i in 1..10_000 {
        let alt = dest_dir.join(format!("{stem} ({i}){ext}"));
        if !alt.exists() {
            return alt;
        }
    }
    dest_dir.join(file_name)
}

fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            let child_dst = dst.join(entry.file_name());
            copy_recursive(&entry.path(), &child_dst)?;
        }
    } else {
        std::fs::copy(src, dst)?;
    }
    Ok(())
}

/// Pastes items from `clipboard` into `dest_dir`. Clears `clipboard` on `Cut`.
pub fn paste_items(clipboard: &mut FileClipboard, dest_dir: &Path) -> ActionResult {
    let Some(op) = clipboard.op else {
        return Ok("Clipboard is empty".to_string());
    };
    if clipboard.paths.is_empty() {
        return Ok("Clipboard is empty".to_string());
    }

    let mut count = 0usize;
    for src in &clipboard.paths {
        let Some(name) = src.file_name() else {
            continue;
        };
        if src.is_dir() && dest_dir.starts_with(src) {
            return Err(format!(
                "Cannot paste {} into its own subdirectory",
                src.display()
            ));
        }
        let dst = unique_dest_path(dest_dir, name);
        match op {
            ClipboardOp::Copy => {
                copy_recursive(src, &dst)
                    .map_err(|e| format!("Copy {} failed: {e}", src.display()))?;
            }
            ClipboardOp::Cut => {
                if std::fs::rename(src, &dst).is_err() {
                    // Cross-volume fallback: copy then remove
                    copy_recursive(src, &dst)
                        .map_err(|e| format!("Move {} failed: {e}", src.display()))?;
                    if src.is_dir() {
                        std::fs::remove_dir_all(src)
                            .map_err(|e| format!("Cleanup {} failed: {e}", src.display()))?;
                    } else {
                        std::fs::remove_file(src)
                            .map_err(|e| format!("Cleanup {} failed: {e}", src.display()))?;
                    }
                }
            }
        }
        count += 1;
    }

    let verb = match op {
        ClipboardOp::Copy => "Copied",
        ClipboardOp::Cut => {
            clipboard.clear();
            "Moved"
        }
    };
    Ok(format!("{verb} {count} item(s) to {}", dest_dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_rename_copy_paste_delete_roundtrip() {
        let base = std::env::temp_dir().join("rust_glass_explorer_actions_test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let sub = create_folder(&base, "sub").unwrap();
        let file = create_file(&base, "hello.txt").unwrap();
        let renamed = rename_item(&file, "world.txt").unwrap();
        assert!(renamed.exists());

        let mut cb = FileClipboard::default();
        cb.set(ClipboardOp::Copy, vec![renamed.clone()]);
        paste_items(&mut cb, &sub).unwrap();
        assert!(sub.join("world.txt").exists());

        delete_items(&[base.clone()], false).unwrap();
        assert!(!base.exists());
    }
}
