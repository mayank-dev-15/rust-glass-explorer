//! Lightweight Win32 directory change watcher using `FindFirstChangeNotificationW`.

use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE,
};
use windows_sys::Win32::System::Threading::WaitForSingleObject;

pub struct DirWatcher {
    watched_path: Option<PathBuf>,
    handle: HANDLE,
}

unsafe impl Send for DirWatcher {}

impl DirWatcher {
    pub fn new() -> Self {
        Self {
            watched_path: None,
            handle: INVALID_HANDLE_VALUE,
        }
    }

    pub fn watch(&mut self, path: Option<&Path>) {
        if self.watched_path.as_deref() == path {
            return;
        }
        self.stop();
        let Some(p) = path else { return };
        if !p.is_dir() {
            return;
        }
        let wide: Vec<u16> = p
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let flags = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        let h = unsafe { FindFirstChangeNotificationW(wide.as_ptr(), 0, flags) };
        if h != INVALID_HANDLE_VALUE && !h.is_null() {
            self.handle = h;
            self.watched_path = Some(p.to_path_buf());
        }
    }

    /// Non-blocking poll: returns `true` if the watched directory changed since last poll.
    pub fn poll_changed(&mut self) -> bool {
        if self.handle == INVALID_HANDLE_VALUE || self.handle.is_null() {
            return false;
        }
        let res = unsafe { WaitForSingleObject(self.handle, 0) };
        if res == WAIT_OBJECT_0 {
            unsafe {
                FindNextChangeNotification(self.handle);
            }
            return true;
        }
        false
    }

    pub fn stop(&mut self) {
        if self.handle != INVALID_HANDLE_VALUE && !self.handle.is_null() {
            unsafe {
                FindCloseChangeNotification(self.handle);
                let _ = CloseHandle(self.handle);
            }
            self.handle = INVALID_HANDLE_VALUE;
        }
        self.watched_path = None;
    }
}

impl Drop for DirWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}
