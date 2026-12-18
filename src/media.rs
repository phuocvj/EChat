use anyhow::{anyhow, Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_IMAGES_PER_SEND: usize = 9;
pub const MAX_FILES_PER_SEND: usize = 5;
pub const MAX_ORIGINAL_BYTES: usize = 20 * 1024 * 1024; // 20 MB per image
pub const MAX_DOC_BYTES: usize = 50 * 1024 * 1024; // 50 MB per document file
pub const CHUNK_SIZE: usize = 512 * 1024; // 512 KB binary per chunk
const MAX_THUMB_BYTES: usize = 270_000; // Fits safely under 300 KB DB limit while preserving crisp HD preview

#[derive(Debug, Clone)]
pub struct PreparedFile {
    pub path: PathBuf,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct PreparedImage {
    pub filename: String,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    pub original_bytes: Vec<u8>,
    pub thumb_bytes: Vec<u8>,
}

impl PreparedImage {
    pub fn total_chunks(&self) -> usize {
        self.original_bytes.len().div_ceil(CHUNK_SIZE).max(1)
    }
}

pub fn format_bytes(size: usize) -> String {
    if size >= 1024 * 1024 {
        format!("{:.2} MB", size as f64 / (1024.0 * 1024.0))
    } else if size >= 1024 {
        format!("{:.1} KB", size as f64 / 1024.0)
    } else {
        format!("{size} B")
    }
}

fn guess_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("bmp") => "image/bmp",
        Some("pdf") => "application/pdf",
        Some("doc") => "application/msword",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("xls") => "application/vnd.ms-excel",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("ppt") => "application/vnd.ms-powerpoint",
        Some("pptx") => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Some("csv") => "text/csv",
        Some("txt" | "md" | "log") => "text/plain",
        Some("json") => "application/json",
        Some("xml") => "application/xml",
        Some("zip") => "application/zip",
        Some("rar") => "application/vnd.rar",
        Some("7z") => "application/x-7z-compressed",
        _ => "application/octet-stream",
    }
}

pub fn file_type_badge(filename: &str, kind: &str) -> &'static str {
    if kind != "file" {
        return "[IMG]";
    }
    match Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("pdf") => "[PDF]",
        Some("doc" | "docx" | "rtf" | "odt") => "[WORD]",
        Some("xls" | "xlsx" | "csv" | "ods") => "[EXCEL]",
        Some("ppt" | "pptx" | "odp") => "[PPT]",
        Some("zip" | "rar" | "7z" | "tar" | "gz") => "[ZIP]",
        Some("txt" | "md" | "json" | "xml" | "log") => "[TXT]",
        _ => "[FILE]",
    }
}

pub fn prepare_document_file(path: &Path) -> Result<PreparedFile> {
    let meta = fs::metadata(path)
        .with_context(|| format!("Không tìm thấy file {}", path.display()))?;
    if !meta.is_file() {
        return Err(anyhow!("Đường dẫn không phải là file: {}", path.display()));
    }
    let size = meta.len() as usize;
    if size == 0 {
        return Err(anyhow!("File rỗng (0 B): {}", path.display()));
    }
    if size > MAX_DOC_BYTES {
        return Err(anyhow!(
            "File {} vượt quá giới hạn 50 MB ({})",
            path.display(),
            format_bytes(size)
        ));
    }
    let filename = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "document.bin".to_string());

    Ok(PreparedFile {
        path: path.to_path_buf(),
        filename,
        mime_type: guess_mime(path).to_string(),
        size_bytes: size,
    })
}

pub fn is_image_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp")
    )
}

/// Loads an image from disk:
/// - Keeps `original_bytes` 100% lossless & untouched for full-quality download.
/// - Produces a compact optimized JPEG preview (`thumb_bytes`) for fast chat display.
pub fn prepare_image(path: &Path) -> Result<PreparedImage> {
    let original_bytes = fs::read(path)
        .with_context(|| format!("Không đọc được file ảnh {}", path.display()))?;
    let filename = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "image.jpg".to_string());
    prepare_image_from_bytes(filename, guess_mime(path).to_string(), original_bytes)
}

/// Prepares an image directly from in-memory bytes (e.g. clipboard screenshot / copied image).
pub fn prepare_image_from_bytes(
    filename: String,
    mime_type: String,
    original_bytes: Vec<u8>,
) -> Result<PreparedImage> {
    if original_bytes.is_empty() {
        return Err(anyhow!("Ảnh rỗng: {filename}"));
    }
    if original_bytes.len() > MAX_ORIGINAL_BYTES {
        return Err(anyhow!(
            "Ảnh {filename} vượt quá giới hạn 20 MB ({})",
            format_bytes(original_bytes.len())
        ));
    }

    let img = image::load_from_memory(&original_bytes)
        .with_context(|| format!("Định dạng ảnh không hợp lệ: {filename}"))?;
    let (width, height) = img.dimensions();

    // Create optimized HD preview JPEG (up to 1280px, adaptive quality under 270 KB)
    // Crisp enough for full-screen HD preview while still ~90-98% smaller than original photos.
    let preview = if width > 1280 || height > 1280 {
        img.resize(1280, 1280, FilterType::Lanczos3)
    } else {
        img
    };
    let rgb = preview.to_rgb8();
    let mut thumb_bytes = Vec::new();
    for quality in [84u8, 76, 66, 56, 45] {
        thumb_bytes.clear();
        let mut enc = JpegEncoder::new_with_quality(&mut thumb_bytes, quality);
        enc.encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .context("Không thể nén ảnh preview tối ưu")?;
        if thumb_bytes.len() <= MAX_THUMB_BYTES {
            break;
        }
    }

    // Fallback resize if image is extremely detailed noise and still exceeds limit
    if thumb_bytes.len() > MAX_THUMB_BYTES {
        let smaller = preview.resize(720, 720, FilterType::Lanczos3).to_rgb8();
        thumb_bytes.clear();
        let mut enc = JpegEncoder::new_with_quality(&mut thumb_bytes, 72);
        enc.encode(
            smaller.as_raw(),
            smaller.width(),
            smaller.height(),
            image::ExtendedColorType::Rgb8,
        )
        .context("Không thể nén ảnh preview tối ưu")?;
    }

    // If the original image is already <= 1280px and smaller than the JPEG re-encode,
    // use original bytes directly as the preview so tiny PNGs/memes stay razor sharp!
    if width <= 1280
        && height <= 1280
        && original_bytes.len() < thumb_bytes.len()
        && original_bytes.len() <= MAX_THUMB_BYTES
    {
        thumb_bytes = original_bytes.clone();
    }

    Ok(PreparedImage {
        filename,
        mime_type,
        width,
        height,
        original_bytes,
        thumb_bytes,
    })
}

fn crop_center_square(img: &DynamicImage) -> DynamicImage {
    let (w, h) = img.dimensions();
    let side = w.min(h).max(1);
    let x = (w.saturating_sub(side)) / 2;
    let y = (h.saturating_sub(side)) / 2;
    img.crop_imm(x, y, side, side)
}

fn crop_zoomed_viewport(
    img: &DynamicImage,
    zoom_pct: u16,
    pan_x: f32,
    pan_y: f32,
) -> DynamicImage {
    let zoom = (zoom_pct.clamp(100, 400) as f32) / 100.0;
    if zoom <= 1.01 {
        return img.clone();
    }
    let (w, h) = img.dimensions();
    let crop_w = ((w as f32) / zoom).round().clamp(1.0, w as f32) as u32;
    let crop_h = ((h as f32) / zoom).round().clamp(1.0, h as f32) as u32;
    let max_x = w.saturating_sub(crop_w);
    let max_y = h.saturating_sub(crop_h);
    let fx = (0.5 + pan_x.clamp(-0.5, 0.5)).clamp(0.0, 1.0);
    let fy = (0.5 + pan_y.clamp(-0.5, 0.5)).clamp(0.0, 1.0);
    let x = ((max_x as f32) * fx).round() as u32;
    let y = ((max_y as f32) * fy).round() as u32;
    img.crop_imm(x.min(max_x), y.min(max_y), crop_w, crop_h)
}

fn image_to_halfblock_lines(img: &DynamicImage, target_w: u32, target_h: u32) -> Vec<Line<'static>> {
    let resized = img
        .resize_exact(target_w, target_h, FilterType::Lanczos3)
        .unsharpen(0.7, 3)
        .to_rgb8();
    let mut lines = Vec::with_capacity((target_h / 2) as usize);

    for y in (0..target_h).step_by(2) {
        let mut spans = Vec::with_capacity(target_w as usize);
        for x in 0..target_w {
            let top = resized.get_pixel(x, y);
            let bot = if y + 1 < target_h {
                resized.get_pixel(x, y + 1)
            } else {
                top
            };
            let style = Style::default()
                .fg(Color::Rgb(top[0], top[1], top[2]))
                .bg(Color::Rgb(bot[0], bot[1], bot[2]));
            spans.push(Span::styled("▀", style));
        }
        lines.push(Line::from(spans));
    }
    lines
}

/// Decodes an image and center-crops it to a clean 1:1 square `DynamicImage`
/// for `ratatui-image` inline chat thumbnails.
pub fn decode_square_image(thumb_bytes: &[u8]) -> Result<DynamicImage> {
    let img = image::load_from_memory(thumb_bytes).context("Cannot decode square image")?;
    Ok(crop_center_square(&img))
}

/// Decodes an image and applies the requested zoom & pan viewport crop for `ratatui-image` viewer.
pub fn decode_zoomed_image(
    bytes: &[u8],
    zoom_pct: u16,
    pan_x: f32,
    pan_y: f32,
) -> Result<DynamicImage> {
    let img = image::load_from_memory(bytes).context("Cannot decode viewer image")?;
    Ok(crop_zoomed_viewport(&img, zoom_pct, pan_x, pan_y))
}

/// Renders a 1:1 center-cropped square inline thumbnail into true-color half-block (`▀`) lines
/// (used as a clean fallback for partially scrolled tiles at viewport edges).
pub fn render_square_thumb_lines(
    thumb_bytes: &[u8],
    cols: u16,
    rows: u16,
) -> Result<Vec<Line<'static>>> {
    let target_w = cols.max(4) as u32;
    let target_h = (rows.max(2) as u32) * 2;
    let img = image::load_from_memory(thumb_bytes).context("Cannot decode square thumbnail")?;
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Ok(Vec::new());
    }
    let square = crop_center_square(&img);
    Ok(image_to_halfblock_lines(&square, target_w, target_h))
}

/// Renders an optimized preview image into true-color UTF-8 half-block (`▀`) terminal lines.
#[cfg(test)]
pub fn render_preview_lines(
    thumb_bytes: &[u8],
    max_cols: u16,
    max_rows: u16,
) -> Result<Vec<Line<'static>>> {
    if max_cols < 4 || max_rows < 2 {
        return Ok(Vec::new());
    }
    let img = image::load_from_memory(thumb_bytes).context("Cannot decode preview thumbnail")?;
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Ok(Vec::new());
    }
    let max_px_w = max_cols as u32;
    let max_px_h = (max_rows as u32) * 2;
    let scale = (max_px_w as f64 / w as f64).min(max_px_h as f64 / h as f64);
    let target_w = ((w as f64 * scale).round() as u32).clamp(2, max_px_w);
    let mut target_h = ((h as f64 * scale).round() as u32).clamp(2, max_px_h);
    if target_h % 2 != 0 && target_h > 2 {
        target_h -= 1;
    }
    Ok(image_to_halfblock_lines(&img, target_w, target_h))
}

/// Parses pasted paths (supports Windows "Copy as path" quoted paths, macOS Finder/Terminal
/// single-quoted or backslash-escaped paths, and newline-separated lists).
pub fn parse_pasted_paths(text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote_char: Option<char> = None;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' | '\'' if quote_char.is_none() && current.trim().is_empty() => {
                quote_char = Some(ch);
            }
            c if quote_char == Some(c) => {
                quote_char = None;
                if !current.trim().is_empty() {
                    out.push(PathBuf::from(current.trim()));
                    current.clear();
                }
            }
            '\\' if quote_char.is_none() && current.starts_with('/') => {
                if let Some(&next) = chars.peek() {
                    if matches!(
                        next,
                        ' ' | '\'' | '"' | '(' | ')' | '[' | ']' | '&' | ';' | '\\'
                    ) {
                        current.push(chars.next().unwrap());
                        continue;
                    }
                }
                current.push(ch);
            }
            '\n' | '\r' if quote_char.is_none() => {
                if !current.trim().is_empty() {
                    out.push(PathBuf::from(current.trim()));
                    current.clear();
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        out.push(PathBuf::from(current.trim()));
    }
    out
}

/// Saves downloaded full-quality original bytes to `%USERPROFILE%\Downloads\EChat\<filename>`.
/// Avoids overwriting existing files by appending ` (1)`, ` (2)`, etc.
pub fn save_original_to_downloads(filename: &str, bytes: &[u8]) -> Result<PathBuf> {
    let base_dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("EChat");
    fs::create_dir_all(&base_dir)
        .with_context(|| format!("Không tạo được thư mục {}", base_dir.display()))?;

    // Sanitize filename to prevent path traversal
    let safe_name: String = Path::new(filename)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "image.jpg".to_string())
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();

    let safe_name = if safe_name.trim().is_empty() {
        "image.jpg".to_string()
    } else {
        safe_name
    };

    let mut dest = base_dir.join(&safe_name);
    if dest.exists() {
        let stem = Path::new(&safe_name)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "image".to_string());
        let ext = Path::new(&safe_name)
            .extension()
            .map(|s| format!(".{}", s.to_string_lossy()))
            .unwrap_or_default();
        for n in 1..1000 {
            let candidate = base_dir.join(format!("{stem} ({n}){ext}"));
            if !candidate.exists() {
                dest = candidate;
                break;
            }
        }
    }

    fs::write(&dest, bytes)
        .with_context(|| format!("Không thể lưu ảnh vào {}", dest.display()))?;
    Ok(dest)
}

/// Saves the optimized HD preview to a temp file and opens it in the system photo viewer
/// for crystal-sharp viewing without waiting to download the full multi-MB original.
pub fn open_preview_in_os(attachment_id: uuid::Uuid, thumb_bytes: &[u8]) -> Result<PathBuf> {
    let ext = if thumb_bytes.starts_with(b"\x89PNG") {
        "png"
    } else if thumb_bytes.starts_with(b"GIF8") {
        "gif"
    } else if thumb_bytes.starts_with(b"RIFF") {
        "webp"
    } else {
        "jpg"
    };
    let dir = std::env::temp_dir().join("echat_previews");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("preview_{attachment_id}.{ext}"));
    fs::write(&path, thumb_bytes)?;
    open_file_in_os(&path);
    Ok(path)
}

/// Opens a saved file using the system default application (Windows Photos / macOS Preview / xdg-open).
pub fn open_file_in_os(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use std::ptr;

        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut core::ffi::c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }

        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let file: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            ShellExecuteW(
                ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                ptr::null(),
                ptr::null(),
                1, // SW_SHOWNORMAL
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        use std::process::{Command, Stdio};
        let _ = Command::new("/usr/bin/open")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::process::{Command, Stdio};
        let _ = Command::new("xdg-open")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// Opens the native multi-select file picker dialog allowing the user to pick up to 9 image files.
pub fn pick_image_files_dialog() -> Vec<PathBuf> {
    pick_files_dialog_with_filter(
        "Image Files (*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp)\0*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp\0All Files (*.*)\0*.*\0\0",
        "Chọn tối đa 9 ảnh để gửi vào EChat\0",
        true,
    )
}

/// Opens the native multi-select file picker dialog for Documents (Word, Excel, PPT, PDF, ZIP...).
pub fn pick_document_files_dialog() -> Vec<PathBuf> {
    pick_files_dialog_with_filter(
        "Documents (*.pdf;*.doc;*.docx;*.xls;*.xlsx;*.ppt;*.pptx;*.txt;*.csv;*.zip;*.rar;*.7z)\0*.pdf;*.doc;*.docx;*.xls;*.xlsx;*.ppt;*.pptx;*.txt;*.csv;*.zip;*.rar;*.7z\0All Files (*.*)\0*.*\0\0",
        "Chọn tối đa 5 file tài liệu để gửi vào EChat\0",
        false,
    )
}

fn pick_files_dialog_with_filter(filter_str: &str, title_str: &str, images_only: bool) -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let _ = images_only;
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        use std::ptr;

        #[repr(C)]
        struct OpenFileNameW {
            l_struct_size: u32,
            hwnd_owner: *mut core::ffi::c_void,
            h_instance: *mut core::ffi::c_void,
            lpstr_filter: *const u16,
            lpstr_custom_filter: *mut u16,
            n_max_cust_filter: u32,
            n_filter_index: u32,
            lpstr_file: *mut u16,
            n_max_file: u32,
            lpstr_file_title: *mut u16,
            n_max_file_title: u32,
            lpstr_initial_dir: *const u16,
            lpstr_title: *const u16,
            flags: u32,
            n_file_offset: u16,
            n_file_extension: u16,
            lpstr_def_ext: *const u16,
            l_cust_data: isize,
            lpfn_hook: *mut core::ffi::c_void,
            lp_template_name: *const u16,
            pv_reserved: *mut core::ffi::c_void,
            dw_reserved: u32,
            flags_ex: u32,
        }

        #[link(name = "comdlg32")]
        extern "system" {
            fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
        }

        const OFN_ALLOWMULTISELECT: u32 = 0x0000_0200;
        const OFN_EXPLORER: u32 = 0x0008_0000;
        const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
        const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
        const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

        let filter: Vec<u16> = filter_str.encode_utf16().collect();
        let title: Vec<u16> = title_str.encode_utf16().collect();

        // 32K UTF-16 buffer easily holds 9+ long Windows paths
        let mut buf: Vec<u16> = vec![0u16; 32768];
        let mut ofn = OpenFileNameW {
            l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
            hwnd_owner: ptr::null_mut(),
            h_instance: ptr::null_mut(),
            lpstr_filter: filter.as_ptr(),
            lpstr_custom_filter: ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: buf.as_mut_ptr(),
            n_max_file: buf.len() as u32,
            lpstr_file_title: ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: ptr::null(),
            lpstr_title: title.as_ptr(),
            flags: OFN_ALLOWMULTISELECT
                | OFN_EXPLORER
                | OFN_FILEMUSTEXIST
                | OFN_PATHMUSTEXIST
                | OFN_NOCHANGEDIR,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: ptr::null(),
            l_cust_data: 0,
            lpfn_hook: ptr::null_mut(),
            lp_template_name: ptr::null(),
            pv_reserved: ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };

        let ok = unsafe { GetOpenFileNameW(&mut ofn) };
        if ok == 0 {
            return Vec::new();
        }

        // Parse double-null-terminated UTF-16 list
        let mut parts: Vec<OsString> = Vec::new();
        let mut start = 0usize;
        while start < buf.len() && buf[start] != 0 {
            let mut end = start;
            while end < buf.len() && buf[end] != 0 {
                end += 1;
            }
            parts.push(OsString::from_wide(&buf[start..end]));
            start = end + 1;
        }

        if parts.is_empty() {
            Vec::new()
        } else if parts.len() == 1 {
            vec![PathBuf::from(&parts[0])]
        } else {
            let dir = PathBuf::from(&parts[0]);
            parts[1..].iter().map(|name| dir.join(name)).collect()
        }
    }
    #[cfg(target_os = "macos")]
    {
        use std::process::{Command, Stdio};

        let _ = filter_str;
        let prompt = title_str.trim_end_matches('\0');
        let script = if images_only {
            r#"
on run argv
    set promptText to item 1 of argv
    set chosen to choose file with prompt promptText of type {"public.png", "public.jpeg", "org.webmproject.webp", "com.compuserve.gif", "com.microsoft.bmp", "png", "jpg", "jpeg", "webp", "gif", "bmp"} with multiple selections allowed
    set outText to ""
    repeat with f in chosen
        set outText to outText & POSIX path of f & linefeed
    end repeat
    return outText
end run
"#
        } else {
            r#"
on run argv
    set promptText to item 1 of argv
    set chosen to choose file with prompt promptText with multiple selections allowed
    set outText to ""
    repeat with f in chosen
        set outText to outText & POSIX path of f & linefeed
    end repeat
    return outText
end run
"#
        };

        let Ok(output) = Command::new("/usr/bin/osascript")
            .args(["-e", script, prompt])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return Vec::new();
        };

        if !output.status.success() {
            return Vec::new();
        }

        String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .collect()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (filter_str, title_str, images_only);
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};

    #[test]
    fn optimize_preserves_original_and_renders_preview() {
        // Pseudo-random photo-like texture so PNG isn't trivially RLE-compressed
        let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(800, 600, |x, y| {
            let v = x.wrapping_mul(374761393).wrapping_add(y.wrapping_mul(668265263));
            let v = (v ^ (v >> 13)).wrapping_mul(1274126177);
            Rgb([(v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8])
        });
        let tmp = std::env::temp_dir().join("echat_test_img.png");
        img.save(&tmp).expect("save png");
        let raw = fs::read(&tmp).unwrap();

        let prepared = prepare_image(&tmp).expect("prepare");
        let _ = fs::remove_file(&tmp);

        assert_eq!(prepared.width, 800);
        assert_eq!(prepared.height, 600);
        assert_eq!(prepared.original_bytes, raw);
        assert!(prepared.thumb_bytes.len() < raw.len());

        let lines = render_preview_lines(&prepared.thumb_bytes, 40, 15).expect("preview");
        assert!(!lines.is_empty());

        let sq_img = decode_square_image(&prepared.thumb_bytes).expect("square decode");
        assert_eq!(sq_img.width(), sq_img.height());
        let sq_lines = render_square_thumb_lines(&prepared.thumb_bytes, 20, 10).expect("square");
        assert_eq!(sq_lines.len(), 10);

        let base_thumb = decode_zoomed_image(&prepared.thumb_bytes, 100, 0.0, 0.0).expect("base");
        let zoomed =
            decode_zoomed_image(&prepared.thumb_bytes, 200, 0.25, -0.25).expect("zoomed decode");
        assert_eq!(zoomed.width(), base_thumb.width() / 2);
        assert_eq!(zoomed.height(), base_thumb.height() / 2);
    }

    #[test]
    fn parse_quoted_windows_paths() {
        let pasted = "\"C:\\Users\\Test\\a 1.png\"\r\n\"D:\\Photos\\b.jpg\"";
        let paths = parse_pasted_paths(pasted);
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0], PathBuf::from(r"C:\Users\Test\a 1.png"));
        assert_eq!(paths[1], PathBuf::from(r"D:\Photos\b.jpg"));
    }

    #[test]
    fn parse_macos_quoted_and_escaped_paths() {
        let pasted = "'/Users/test/My Photo.png'\n/Users/test/Doc\\ (1).pdf";
        let paths = parse_pasted_paths(pasted);
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0], PathBuf::from("/Users/test/My Photo.png"));
        assert_eq!(paths[1], PathBuf::from("/Users/test/Doc (1).pdf"));
    }
}
