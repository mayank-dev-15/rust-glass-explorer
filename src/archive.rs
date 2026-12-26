use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const EOCD_SIG: u32 = 0x0605_4b50;
const ZIP64_EOCD_LOCATOR_SIG: u32 = 0x0706_4b50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
const CDH_SIG: u32 = 0x0201_4b50;
const EOCD_MIN_SIZE: usize = 22;
const MAX_COMMENT_SIZE: usize = 65_535;

/// Metadata for a single entry inside a ZIP-family archive.
#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub method: u16,
    pub crc32: u32,
    pub mod_time_str: String,
}

/// Parsed central directory summary for an archive.
#[derive(Debug, Clone)]
pub struct ArchiveInfo {
    pub path: PathBuf,
    pub entries: Vec<ArchiveEntry>,
    pub total_compressed: u64,
    pub total_uncompressed: u64,
    pub comment: String,
}

/// Returns `true` for ZIP-container extensions supported by the central directory parser.
pub fn is_archive_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "zip" | "apk" | "jar" | "docx" | "xlsx" | "pptx" | "whl" | "epub" | "odt" | "ods" | "odp"
    )
}

/// Human-readable label for a ZIP compression method code.
pub fn compression_method_label(method: u16) -> &'static str {
    match method {
        0 => "Store",
        8 => "Deflate",
        9 => "Deflate64",
        12 => "BZip2",
        14 => "LZMA",
        93 => "Zstd",
        95 => "XZ",
        99 => "AES",
        _ => "Unknown",
    }
}

#[inline]
fn read_u16_le(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

#[inline]
fn read_u32_le(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[inline]
fn read_u64_le(data: &[u8], off: usize) -> Option<u64> {
    let b = data.get(off..off + 8)?;
    Some(u64::from_le_bytes([
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
    ]))
}

fn format_dos_datetime(dos_date: u16, dos_time: u16) -> String {
    if dos_date == 0 && dos_time == 0 {
        return String::new();
    }
    let year = 1980 + ((dos_date >> 9) & 0x7F) as u32;
    let month = ((dos_date >> 5) & 0x0F).clamp(1, 12);
    let day = (dos_date & 0x1F).clamp(1, 31);
    let hour = ((dos_time >> 11) & 0x1F).min(23);
    let min = ((dos_time >> 5) & 0x3F).min(59);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02}")
}

fn find_eocd_offset(tail: &[u8]) -> Option<usize> {
    if tail.len() < EOCD_MIN_SIZE {
        return None;
    }
    let max_start = tail.len() - EOCD_MIN_SIZE;
    for i in (0..=max_start).rev() {
        if read_u32_le(tail, i) == Some(EOCD_SIG) {
            let comment_len = read_u16_le(tail, i + 20)? as usize;
            if i + EOCD_MIN_SIZE + comment_len == tail.len() {
                return Some(i);
            }
        }
    }
    None
}

fn parse_zip64_extra(extra: &[u8], uncomp: &mut u64, comp: &mut u64) {
    let mut pos = 0usize;
    while pos + 4 <= extra.len() {
        let Some(header_id) = read_u16_le(extra, pos) else {
            break;
        };
        let Some(data_size) = read_u16_le(extra, pos + 2) else {
            break;
        };
        let start = pos + 4;
        let end = start.saturating_add(data_size as usize).min(extra.len());
        if header_id == 0x0001 {
            let field = &extra[start..end];
            let mut fpos = 0usize;
            if *uncomp == u32::MAX as u64 {
                if let Some(v) = read_u64_le(field, fpos) {
                    *uncomp = v;
                    fpos += 8;
                }
            }
            if *comp == u32::MAX as u64 {
                if let Some(v) = read_u64_le(field, fpos) {
                    *comp = v;
                }
            }
            break;
        }
        pos = end;
    }
}

fn parse_central_directory(
    cd: &[u8],
    expected_entries: Option<u64>,
    source_path: &Path,
    comment: String,
) -> Result<ArchiveInfo, String> {
    let mut pos = 0usize;
    let mut entries = Vec::new();
    let mut total_compressed = 0_u64;
    let mut total_uncompressed = 0_u64;

    while pos + 46 <= cd.len() {
        if let Some(limit) = expected_entries {
            if entries.len() as u64 >= limit {
                break;
            }
        }
        let sig = read_u32_le(cd, pos).ok_or_else(|| "Truncated ZIP central directory".to_string())?;
        if sig != CDH_SIG {
            break;
        }
        let method = read_u16_le(cd, pos + 10).unwrap_or(0);
        let mod_time = read_u16_le(cd, pos + 12).unwrap_or(0);
        let mod_date = read_u16_le(cd, pos + 14).unwrap_or(0);
        let crc32 = read_u32_le(cd, pos + 16).unwrap_or(0);
        let mut comp = read_u32_le(cd, pos + 20).unwrap_or(0) as u64;
        let mut uncomp = read_u32_le(cd, pos + 24).unwrap_or(0) as u64;
        let name_len = read_u16_le(cd, pos + 28).unwrap_or(0) as usize;
        let extra_len = read_u16_le(cd, pos + 30).unwrap_or(0) as usize;
        let comment_len = read_u16_le(cd, pos + 32).unwrap_or(0) as usize;

        let name_start = pos + 46;
        let name_end = name_start.saturating_add(name_len);
        let extra_end = name_end.saturating_add(extra_len);
        let next_pos = extra_end.saturating_add(comment_len);
        if next_pos > cd.len() {
            return Err("Truncated ZIP central directory entry".to_string());
        }

        let raw_name = &cd[name_start..name_end];
        let extra = &cd[name_end..extra_end];
        if comp == u32::MAX as u64 || uncomp == u32::MAX as u64 {
            parse_zip64_extra(extra, &mut uncomp, &mut comp);
        }

        let norm_path = String::from_utf8_lossy(raw_name).replace('\\', "/");
        let is_dir = norm_path.ends_with('/');
        let trimmed = norm_path.trim_end_matches('/');
        let name = trimmed
            .rsplit('/')
            .next()
            .unwrap_or(trimmed)
            .to_string();

        if !is_dir {
            total_compressed = total_compressed.saturating_add(comp);
            total_uncompressed = total_uncompressed.saturating_add(uncomp);
        }

        entries.push(ArchiveEntry {
            path: norm_path,
            name,
            is_dir,
            compressed_size: comp,
            uncompressed_size: uncomp,
            method,
            crc32,
            mod_time_str: format_dos_datetime(mod_date, mod_time),
        });

        pos = next_pos;
    }

    Ok(ArchiveInfo {
        path: source_path.to_path_buf(),
        entries,
        total_compressed,
        total_uncompressed,
        comment,
    })
}

/// Pure-Rust ZIP central directory parser operating on an in-memory byte slice.
pub fn list_zip_bytes(data: &[u8], source_path: &Path) -> Result<ArchiveInfo, String> {
    let tail_len = data.len().min(EOCD_MIN_SIZE + MAX_COMMENT_SIZE);
    let tail_base = data.len() - tail_len;
    let tail = &data[tail_base..];
    let eocd_rel = find_eocd_offset(tail)
        .ok_or_else(|| "Not a valid ZIP archive (EOCD record not found)".to_string())?;
    let eocd_abs = tail_base + eocd_rel;

    let mut total_entries = read_u16_le(data, eocd_abs + 10).unwrap_or(0) as u64;
    let mut cd_size = read_u32_le(data, eocd_abs + 12).unwrap_or(0) as u64;
    let mut cd_offset = read_u32_le(data, eocd_abs + 16).unwrap_or(0) as u64;
    let comment_len = read_u16_le(data, eocd_abs + 20).unwrap_or(0) as usize;
    let comment_start = eocd_abs + EOCD_MIN_SIZE;
    let comment_end = comment_start.saturating_add(comment_len).min(data.len());
    let comment = String::from_utf8_lossy(&data[comment_start..comment_end]).into_owned();

    // Check ZIP64 EOCD locator immediately preceding EOCD.
    if (cd_offset == u32::MAX as u64 || cd_size == u32::MAX as u64 || total_entries == u16::MAX as u64)
        && eocd_abs >= 20
        && read_u32_le(data, eocd_abs - 20) == Some(ZIP64_EOCD_LOCATOR_SIG)
    {
        if let Some(z64_off) = read_u64_le(data, eocd_abs - 12) {
            let z64_off = z64_off as usize;
            if z64_off + 56 <= data.len() && read_u32_le(data, z64_off) == Some(ZIP64_EOCD_SIG) {
                total_entries = read_u64_le(data, z64_off + 32).unwrap_or(total_entries);
                cd_size = read_u64_le(data, z64_off + 40).unwrap_or(cd_size);
                cd_offset = read_u64_le(data, z64_off + 48).unwrap_or(cd_offset);
            }
        }
    }

    let start = cd_offset as usize;
    let end = start.saturating_add(cd_size as usize);
    if end > data.len() {
        return Err("ZIP central directory extends past end of file".to_string());
    }

    parse_central_directory(&data[start..end], Some(total_entries), source_path, comment)
}

/// Fast ZIP/APK/JAR/DOCX/XLSX/WHL listing that reads only EOCD + central directory from disk.
pub fn list_archive(path: &Path) -> Result<ArchiveInfo, String> {
    let mut file = File::open(path).map_err(|e| format!("Cannot open archive: {e}"))?;
    let file_len = file
        .metadata()
        .map_err(|e| format!("Cannot stat archive: {e}"))?
        .len();
    if file_len < EOCD_MIN_SIZE as u64 {
        return Err("File is too small to be a valid ZIP archive".to_string());
    }

    let tail_len = file_len.min((EOCD_MIN_SIZE + MAX_COMMENT_SIZE) as u64) as usize;
    let tail_base = file_len - tail_len as u64;
    file.seek(SeekFrom::Start(tail_base))
        .map_err(|e| format!("Seek failed: {e}"))?;
    let mut tail = vec![0_u8; tail_len];
    file.read_exact(&mut tail)
        .map_err(|e| format!("Read failed: {e}"))?;

    let eocd_rel = find_eocd_offset(&tail)
        .ok_or_else(|| "Not a valid ZIP archive (EOCD record not found)".to_string())?;
    let eocd_abs = tail_base + eocd_rel as u64;

    let mut total_entries = read_u16_le(&tail, eocd_rel + 10).unwrap_or(0) as u64;
    let mut cd_size = read_u32_le(&tail, eocd_rel + 12).unwrap_or(0) as u64;
    let mut cd_offset = read_u32_le(&tail, eocd_rel + 16).unwrap_or(0) as u64;
    let comment_len = read_u16_le(&tail, eocd_rel + 20).unwrap_or(0) as usize;
    let c_start = eocd_rel + EOCD_MIN_SIZE;
    let c_end = c_start.saturating_add(comment_len).min(tail.len());
    let comment = String::from_utf8_lossy(&tail[c_start..c_end]).into_owned();

    if (cd_offset == u32::MAX as u64 || cd_size == u32::MAX as u64 || total_entries == u16::MAX as u64)
        && eocd_abs >= 20
    {
        let mut loc = [0_u8; 20];
        file.seek(SeekFrom::Start(eocd_abs - 20))
            .map_err(|e| format!("ZIP64 locator seek failed: {e}"))?;
        if file.read_exact(&mut loc).is_ok() && read_u32_le(&loc, 0) == Some(ZIP64_EOCD_LOCATOR_SIG)
        {
            if let Some(z64_off) = read_u64_le(&loc, 8) {
                let mut z64 = [0_u8; 56];
                if file.seek(SeekFrom::Start(z64_off)).is_ok()
                    && file.read_exact(&mut z64).is_ok()
                    && read_u32_le(&z64, 0) == Some(ZIP64_EOCD_SIG)
                {
                    total_entries = read_u64_le(&z64, 32).unwrap_or(total_entries);
                    cd_size = read_u64_le(&z64, 40).unwrap_or(cd_size);
                    cd_offset = read_u64_le(&z64, 48).unwrap_or(cd_offset);
                }
            }
        }
    }

    if cd_offset.saturating_add(cd_size) > file_len {
        return Err("ZIP central directory extends past end of file".to_string());
    }
    const MAX_CD_BYTES: u64 = 128 * 1024 * 1024;
    if cd_size > MAX_CD_BYTES {
        return Err("ZIP central directory exceeds safety limit (128 MB)".to_string());
    }

    file.seek(SeekFrom::Start(cd_offset))
        .map_err(|e| format!("Central directory seek failed: {e}"))?;
    let mut cd = vec![0_u8; cd_size as usize];
    file.read_exact(&mut cd)
        .map_err(|e| format!("Central directory read failed: {e}"))?;

    parse_central_directory(&cd, Some(total_entries), path, comment)
}

/// Lists immediate children inside `inner_dir` (e.g. `""` for root, `"src/core"` for nested).
/// Synthesizes virtual directory entries for archives that omit explicit directory records.
pub fn list_entries_in_dir(info: &ArchiveInfo, inner_dir: &str) -> Vec<ArchiveEntry> {
    let prefix = inner_dir
        .replace('\\', "/")
        .trim_matches('/')
        .to_string();
    let prefix_slash = if prefix.is_empty() {
        String::new()
    } else {
        format!("{prefix}/")
    };

    let mut dirs_seen: HashSet<String> = HashSet::new();
    let mut result = Vec::new();

    for entry in &info.entries {
        let p = entry.path.trim_start_matches('/');
        if !prefix_slash.is_empty() && !p.starts_with(&prefix_slash) {
            continue;
        }
        let rest = &p[prefix_slash.len()..];
        let rest = rest.trim_end_matches('/');
        if rest.is_empty() {
            continue;
        }

        if let Some((first, _)) = rest.split_once('/') {
            if dirs_seen.insert(first.to_string()) {
                result.push(ArchiveEntry {
                    path: format!("{prefix_slash}{first}/"),
                    name: first.to_string(),
                    is_dir: true,
                    compressed_size: 0,
                    uncompressed_size: 0,
                    method: 0,
                    crc32: 0,
                    mod_time_str: String::new(),
                });
            }
        } else if entry.is_dir {
            if dirs_seen.insert(rest.to_string()) {
                result.push(entry.clone());
            }
        } else {
            result.push(entry.clone());
        }
    }

    result.sort_unstable_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    result
}

/// Safely extracts a ZIP-family archive (`.zip`, `.apk`, `.jar`, `.docx`, `.xlsx`, `.whl`, etc.)
/// using PowerShell + `.NET System.IO.Compression.ZipFile` with environment-passed paths
/// (no command injection) and Zip-Slip path traversal protection.
pub fn extract_archive_powershell(archive_path: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    if !archive_path.is_file() {
        return Err(format!(
            "Archive file does not exist: {}",
            archive_path.display()
        ));
    }
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed to create destination directory: {e}"))?;

    // PowerShell script reads paths strictly from env vars to avoid quoting/injection issues
    // and enforces Zip-Slip containment check on every entry.
    let ps_script = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$src = $env:RG_ARCHIVE_SRC
$dst = [System.IO.Path]::GetFullPath($env:RG_ARCHIVE_DST)
if (-not $dst.EndsWith([System.IO.Path]::DirectorySeparatorChar)) {
    $dst = $dst + [System.IO.Path]::DirectorySeparatorChar
}
$zip = [System.IO.Compression.ZipFile]::OpenRead($src)
try {
    foreach ($entry in $zip.Entries) {
        if ([string]::IsNullOrEmpty($entry.FullName)) { continue }
        $outPath = [System.IO.Path]::GetFullPath([System.IO.Path]::Combine($dst, $entry.FullName))
        if (-not $outPath.StartsWith($dst, [System.StringComparison]::OrdinalIgnoreCase)) {
            throw "Blocked unsafe archive path: $($entry.FullName)"
        }
        if ($entry.FullName.EndsWith('/') -or $entry.FullName.EndsWith('\')) {
            [System.IO.Directory]::CreateDirectory($outPath) | Out-Null
        } else {
            $parent = [System.IO.Path]::GetDirectoryName($outPath)
            if ($parent) { [System.IO.Directory]::CreateDirectory($parent) | Out-Null }
            [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $outPath, $true)
        }
    }
} finally {
    $zip.Dispose()
}
"#;

    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps_script])
        .env("RG_ARCHIVE_SRC", archive_path)
        .env("RG_ARCHIVE_DST", dest_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed to launch PowerShell: {e}"))?;

    if output.status.success() {
        Ok(dest_dir.to_path_buf())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            format!("Archive extraction failed with exit code {:?}", output.status.code())
        } else {
            stderr
        })
    }
}

/// Runs [`extract_archive_powershell`] on a background thread.
pub fn extract_archive_async(
    archive_path: PathBuf,
    dest_dir: PathBuf,
) -> mpsc::Receiver<Result<PathBuf, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let res = extract_archive_powershell(&archive_path, &dest_dir);
        let _ = tx.send(res);
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal valid stored (method 0) ZIP file in memory for testing.
    fn build_stored_zip(files: &[(&str, &[u8])], comment: &str) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut cd = Vec::new();

        for (name, content) in files {
            let local_off = buf.len() as u32;
            let name_bytes = name.as_bytes();
            let sz = content.len() as u32;

            // Local file header
            buf.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
            buf.extend_from_slice(&20_u16.to_le_bytes()); // version needed
            buf.extend_from_slice(&0_u16.to_le_bytes()); // flags
            buf.extend_from_slice(&0_u16.to_le_bytes()); // method: store
            buf.extend_from_slice(&0x5000_u16.to_le_bytes()); // time 10:00
            buf.extend_from_slice(&0x5821_u16.to_le_bytes()); // date 2024-01-01
            buf.extend_from_slice(&0_u32.to_le_bytes()); // crc32
            buf.extend_from_slice(&sz.to_le_bytes());
            buf.extend_from_slice(&sz.to_le_bytes());
            buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            buf.extend_from_slice(&0_u16.to_le_bytes()); // extra len
            buf.extend_from_slice(name_bytes);
            buf.extend_from_slice(content);

            // Central directory header
            cd.extend_from_slice(&CDH_SIG.to_le_bytes());
            cd.extend_from_slice(&20_u16.to_le_bytes()); // version made by
            cd.extend_from_slice(&20_u16.to_le_bytes()); // version needed
            cd.extend_from_slice(&0_u16.to_le_bytes()); // flags
            cd.extend_from_slice(&0_u16.to_le_bytes()); // method
            cd.extend_from_slice(&0x5000_u16.to_le_bytes());
            cd.extend_from_slice(&0x5821_u16.to_le_bytes());
            cd.extend_from_slice(&0_u32.to_le_bytes());
            cd.extend_from_slice(&sz.to_le_bytes());
            cd.extend_from_slice(&sz.to_le_bytes());
            cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0_u16.to_le_bytes()); // extra len
            cd.extend_from_slice(&0_u16.to_le_bytes()); // comment len
            cd.extend_from_slice(&0_u16.to_le_bytes()); // disk number
            cd.extend_from_slice(&0_u16.to_le_bytes()); // internal attrs
            cd.extend_from_slice(&0_u32.to_le_bytes()); // external attrs
            cd.extend_from_slice(&local_off.to_le_bytes());
            cd.extend_from_slice(name_bytes);
        }

        let cd_off = buf.len() as u32;
        let cd_sz = cd.len() as u32;
        buf.extend_from_slice(&cd);

        let comment_bytes = comment.as_bytes();
        buf.extend_from_slice(&EOCD_SIG.to_le_bytes());
        buf.extend_from_slice(&0_u16.to_le_bytes());
        buf.extend_from_slice(&0_u16.to_le_bytes());
        buf.extend_from_slice(&(files.len() as u16).to_le_bytes());
        buf.extend_from_slice(&(files.len() as u16).to_le_bytes());
        buf.extend_from_slice(&cd_sz.to_le_bytes());
        buf.extend_from_slice(&cd_off.to_le_bytes());
        buf.extend_from_slice(&(comment_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(comment_bytes);
        buf
    }

    #[test]
    fn recognizes_archive_extensions() {
        assert!(is_archive_path(Path::new("app.zip")));
        assert!(is_archive_path(Path::new("build.APK")));
        assert!(is_archive_path(Path::new("lib.jar")));
        assert!(is_archive_path(Path::new("report.docx")));
        assert!(is_archive_path(Path::new("sheet.xlsx")));
        assert!(is_archive_path(Path::new("pkg.whl")));
        assert!(!is_archive_path(Path::new("notes.txt")));
    }

    #[test]
    fn parses_zip_bytes_and_virtual_dirs() {
        let zip = build_stored_zip(
            &[
                ("README.md", b"hello"),
                ("src/main.rs", b"fn main() {}"),
                ("src/ui/mod.rs", b"pub mod ui;"),
            ],
            "rust-glass",
        );
        let info = list_zip_bytes(&zip, Path::new("demo.zip")).expect("valid zip");
        assert_eq!(info.entries.len(), 3);
        assert_eq!(info.total_uncompressed, 5 + 12 + 11);
        assert_eq!(info.comment, "rust-glass");
        assert_eq!(info.entries[0].mod_time_str, "2024-01-01 10:00");

        let root_view = list_entries_in_dir(&info, "");
        assert_eq!(root_view.len(), 2);
        assert!(root_view[0].is_dir && root_view[0].name == "src");
        assert!(!root_view[1].is_dir && root_view[1].name == "README.md");

        let src_view = list_entries_in_dir(&info, "src");
        assert_eq!(src_view.len(), 2);
        assert!(src_view[0].is_dir && src_view[0].name == "ui");
        assert!(!src_view[1].is_dir && src_view[1].name == "main.rs");
    }

    #[test]
    fn reject_invalid_zip() {
        assert!(list_zip_bytes(b"not a zip archive at all", Path::new("bad.zip")).is_err());
    }

    #[test]
    fn list_archive_from_disk_and_extract() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("rg_archive_test_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("sample.zip");
        let bytes = build_stored_zip(&[("hello.txt", b"world"), ("sub/data.txt", b"12345")], "");
        std::fs::write(&zip_path, bytes).unwrap();

        let info = list_archive(&zip_path).expect("list from disk");
        assert_eq!(info.entries.len(), 2);

        let dest = dir.join("out");
        extract_archive_powershell(&zip_path, &dest).expect("extract via powershell");
        assert_eq!(std::fs::read_to_string(dest.join("hello.txt")).unwrap(), "world");
        assert_eq!(
            std::fs::read_to_string(dest.join("sub").join("data.txt")).unwrap(),
            "12345"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
