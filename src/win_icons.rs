//! Real Windows Shell Icon extractor via `SHGetFileInfoW` + `GetDIBits`.

use std::collections::HashMap;
use std::path::Path;

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows_sys::Win32::UI::Shell::{
    SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

pub struct WinIconCache {
    cache: HashMap<String, Option<TextureHandle>>,
}

impl WinIconCache {
    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
        }
    }

    /// Returns a cached Windows shell icon texture for `path` (keyed by extension for regular
    /// files, or full path for `.exe`/`.lnk`/directories).
    pub fn get_icon(&mut self, ctx: &Context, path: &Path, is_dir: bool) -> Option<TextureHandle> {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();

        let key = if is_dir {
            "__dir__".to_string()
        } else if ext == "exe" || ext == "lnk" || ext == "ico" || ext.is_empty() {
            path.to_string_lossy().to_lowercase()
        } else {
            format!(".{ext}")
        };

        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }

        // Cap cache size to avoid unbounded GPU texture allocation
        if self.cache.len() > 512 {
            self.cache.clear();
        }

        let tex = extract_shell_icon(path, is_dir, &ext).map(|img| {
            ctx.load_texture(format!("winicon:{key}"), img, TextureOptions::LINEAR)
        });
        self.cache.insert(key, tex.clone());
        tex
    }
}

fn extract_shell_icon(path: &Path, is_dir: bool, ext: &str) -> Option<ColorImage> {
    let use_real_path = !is_dir && (ext == "exe" || ext == "lnk" || ext == "ico");
    let query_str = if is_dir {
        path.to_string_lossy().to_string()
    } else if use_real_path {
        path.to_string_lossy().to_string()
    } else if ext.is_empty() {
        "file".to_string()
    } else {
        format!("file.{ext}")
    };

    let wide: Vec<u16> = query_str.encode_utf16().chain(std::iter::once(0)).collect();
    let mut shfi: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let (attrs, flags) = if is_dir {
        (FILE_ATTRIBUTE_DIRECTORY, SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES)
    } else if use_real_path {
        (0, SHGFI_ICON | SHGFI_SMALLICON)
    } else {
        (0x80, SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES)
    };

    let ok = unsafe {
        SHGetFileInfoW(
            wide.as_ptr(),
            attrs,
            &mut shfi,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    if ok == 0 || shfi.hIcon.is_null() {
        return None;
    }

    let img = hicon_to_color_image(shfi.hIcon);
    unsafe {
        DestroyIcon(shfi.hIcon);
    }
    img
}

fn hicon_to_color_image(hicon: windows_sys::Win32::UI::WindowsAndMessaging::HICON) -> Option<ColorImage> {
    unsafe {
        let mut ii: ICONINFO = std::mem::zeroed();
        if GetIconInfo(hicon, &mut ii) == 0 {
            return None;
        }
        let hbm = if !ii.hbmColor.is_null() {
            ii.hbmColor
        } else {
            ii.hbmMask
        };
        if hbm.is_null() {
            if !ii.hbmMask.is_null() {
                DeleteObject(ii.hbmMask as _);
            }
            return None;
        }

        let hdc = CreateCompatibleDC(std::ptr::null_mut());
        let w = 16i32;
        let h = 16i32;
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h; // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let copied = GetDIBits(
            hdc,
            hbm,
            0,
            h as u32,
            bgra.as_mut_ptr() as *mut _,
            &mut bmi,
            DIB_RGB_COLORS,
        );

        DeleteDC(hdc);
        if !ii.hbmColor.is_null() {
            DeleteObject(ii.hbmColor as _);
        }
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask as _);
        }

        if copied == 0 {
            return None;
        }

        let mut rgba = Vec::with_capacity(bgra.len());
        let mut has_alpha = false;
        for px in bgra.chunks_exact(4) {
            if px[3] != 0 {
                has_alpha = true;
            }
            rgba.push(px[2]); // R
            rgba.push(px[1]); // G
            rgba.push(px[0]); // B
            rgba.push(px[3]); // A
        }
        if !has_alpha {
            for px in rgba.chunks_exact_mut(4) {
                if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                    px[3] = 255;
                }
            }
        }
        Some(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
    }
}
