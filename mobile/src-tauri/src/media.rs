use anyhow::{anyhow, Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::GenericImageView;
use std::path::Path;

pub const MAX_ORIGINAL_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_DOC_BYTES: usize = 50 * 1024 * 1024;
pub const CHUNK_SIZE: usize = 512 * 1024;
const MAX_THUMB_BYTES: usize = 270_000;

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

pub fn guess_mime(filename: &str) -> &'static str {
    match Path::new(filename)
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
