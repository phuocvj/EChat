use anyhow::{anyhow, Result};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub enum ClipboardContent {
    /// Files copied from Windows Explorer (`Ctrl+C` on 1 or more files)
    Files(Vec<PathBuf>),
    /// Bitmap/PNG image copied from screenshot (`Win+Shift+S`, `PrintScreen`) or browser ("Copy Image")
    Image { filename: String, bytes: Vec<u8> },
    /// Plain text in clipboard
    Text(String),
    Empty,
}

/// Copy UTF-8 text (including Vietnamese & emojis) directly to the Windows clipboard
/// using native Win32 `CF_UNICODETEXT` API with zero external dependencies.
pub fn copy_text(text: &str) -> Result<()> {
    if text.is_empty() {
        return Err(anyhow!("Không có nội dung để copy"));
    }
    #[cfg(windows)]
    {
        win::set_clipboard_unicode(text)
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        Err(anyhow!("Clipboard chỉ hỗ trợ trên Windows"))
    }
}

/// Read files (`CF_HDROP`), images (`PNG` / `CF_DIB`), or text (`CF_UNICODETEXT`)
/// directly from the Windows clipboard.
pub fn read_clipboard() -> ClipboardContent {
    #[cfg(windows)]
    {
        win::read_clipboard_windows()
    }
    #[cfg(not(windows))]
    {
        ClipboardContent::Empty
    }
}

pub fn encode_utf16_nul(text: &str) -> Vec<u16> {
    // Normalize bare `\n` to Windows `\r\n` for seamless pasting into Notepad/Word/Excel
    let mut wide = Vec::with_capacity(text.len() + 4);
    let mut prev_cr = false;
    for ch in text.chars() {
        if ch == '\n' && !prev_cr {
            wide.push('\r' as u16);
        }
        let mut buf = [0u16; 2];
        for unit in ch.encode_utf16(&mut buf) {
            wide.push(*unit);
        }
        prev_cr = ch == '\r';
    }
    wide.push(0);
    wide
}

/// Wrap raw Windows `CF_DIB` bytes with a standard 14-byte `BITMAPFILEHEADER`
/// so the `image` crate can decode it losslessly.
pub fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let bi_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]) as usize;
    if bi_size < 40 || bi_size > dib.len() {
        return None;
    }
    let bi_bit_count = u16::from_le_bytes([dib[14], dib[15]]);
    let bi_compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
    let bi_clr_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]) as usize;

    let extra_palette = if bi_size == 40 && bi_compression == 3 {
        // BI_BITFIELDS appends 3 DWORD color masks right after BITMAPINFOHEADER
        12usize
    } else if bi_bit_count <= 8 {
        let colors = if bi_clr_used > 0 {
            bi_clr_used
        } else {
            1usize << bi_bit_count
        };
        colors.saturating_mul(4)
    } else {
        bi_clr_used.saturating_mul(4)
    };

    let pixel_offset = 14usize.saturating_add(bi_size).saturating_add(extra_palette);
    let file_size = 14usize.saturating_add(dib.len());

    let mut bmp = Vec::with_capacity(file_size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&(pixel_offset as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

#[cfg(windows)]
mod win {
    use super::{dib_to_bmp, encode_utf16_nul, ClipboardContent};
    use anyhow::{anyhow, Result};
    use chrono::Local;
    use std::ffi::c_void;
    use std::io::Cursor;
    use std::path::PathBuf;
    use std::ptr::{copy_nonoverlapping, null_mut};
    use std::slice;
    use std::thread;
    use std::time::Duration;

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(h_wnd_new_owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(u_format: u32, h_mem: *mut c_void) -> *mut c_void;
        fn GetClipboardData(u_format: u32) -> *mut c_void;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn RegisterClipboardFormatW(lpsz_format: *const u16) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
        fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(h_mem: *mut c_void) -> i32;
        fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalSize(h_mem: *mut c_void) -> usize;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn DragQueryFileW(
            h_drop: *mut c_void,
            i_file: u32,
            lpsz_file: *mut u16,
            cch: u32,
        ) -> u32;
    }

    unsafe fn open_clipboard_retry() -> bool {
        for _ in 0..5 {
            if OpenClipboard(null_mut()) != 0 {
                return true;
            }
            thread::sleep(Duration::from_millis(8));
        }
        false
    }

    pub fn set_clipboard_unicode(text: &str) -> Result<()> {
        let wide = encode_utf16_nul(text);
        let byte_len = wide.len() * std::mem::size_of::<u16>();

        unsafe {
            if !open_clipboard_retry() {
                return Err(anyhow!("Clipboard đang bận, vui lòng thử lại"));
            }

            if EmptyClipboard() == 0 {
                CloseClipboard();
                return Err(anyhow!("Không thể xóa bộ đệm clipboard cũ"));
            }

            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if hmem.is_null() {
                CloseClipboard();
                return Err(anyhow!("Không thể cấp phát bộ nhớ clipboard"));
            }

            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                GlobalFree(hmem);
                CloseClipboard();
                return Err(anyhow!("Không thể khóa bộ nhớ clipboard"));
            }

            copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            GlobalUnlock(hmem);

            if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
                GlobalFree(hmem);
                CloseClipboard();
                return Err(anyhow!("Không thể ghi dữ liệu vào clipboard"));
            }

            CloseClipboard();
            Ok(())
        }
    }

    pub fn read_clipboard_windows() -> ClipboardContent {
        unsafe {
            let png_fmt_name: Vec<u16> = "PNG".encode_utf16().chain(std::iter::once(0)).collect();
            let cf_png = RegisterClipboardFormatW(png_fmt_name.as_ptr());

            if !open_clipboard_retry() {
                return ClipboardContent::Empty;
            }

            // 1. Priority: Files copied from Windows Explorer (CF_HDROP)
            if IsClipboardFormatAvailable(CF_HDROP) != 0 {
                let hdrop = GetClipboardData(CF_HDROP);
                if !hdrop.is_null() {
                    let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, null_mut(), 0);
                    let mut paths = Vec::new();
                    for i in 0..count {
                        let needed = DragQueryFileW(hdrop, i, null_mut(), 0);
                        if needed > 0 {
                            let mut buf = vec![0u16; (needed as usize) + 1];
                            let written = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32);
                            if written > 0 {
                                let p = PathBuf::from(String::from_utf16_lossy(&buf[..written as usize]));
                                if p.is_file() {
                                    paths.push(p);
                                }
                            }
                        }
                    }
                    if !paths.is_empty() {
                        CloseClipboard();
                        return ClipboardContent::Files(paths);
                    }
                }
            }

            // 2. Priority: Direct PNG image in clipboard (Snipping Tool / Browser Copy Image)
            if cf_png != 0 && IsClipboardFormatAvailable(cf_png) != 0 {
                let hmem = GetClipboardData(cf_png);
                if !hmem.is_null() {
                    let size = GlobalSize(hmem);
                    let ptr = GlobalLock(hmem) as *const u8;
                    if !ptr.is_null() && size > 8 {
                        let bytes = slice::from_raw_parts(ptr, size).to_vec();
                        GlobalUnlock(hmem);
                        CloseClipboard();
                        let fname = format!(
                            "clipboard_{}.png",
                            Local::now().format("%Y%m%d_%H%M%S")
                        );
                        return ClipboardContent::Image {
                            filename: fname,
                            bytes,
                        };
                    }
                    if !ptr.is_null() {
                        GlobalUnlock(hmem);
                    }
                }
            }

            // 3. Priority: Raw Bitmap screenshot (CF_DIB -> BMP -> lossless PNG)
            if IsClipboardFormatAvailable(CF_DIB) != 0 {
                let hmem = GetClipboardData(CF_DIB);
                if !hmem.is_null() {
                    let size = GlobalSize(hmem);
                    let ptr = GlobalLock(hmem) as *const u8;
                    if !ptr.is_null() && size >= 40 {
                        let dib = slice::from_raw_parts(ptr, size).to_vec();
                        GlobalUnlock(hmem);
                        CloseClipboard();

                        if let Some(bmp) = dib_to_bmp(&dib) {
                            // Re-encode BMP to lossless PNG for compact full-quality transfer
                            if let Ok(img) = image::load_from_memory(&bmp) {
                                let mut png_out = Vec::new();
                                if img
                                    .write_to(&mut Cursor::new(&mut png_out), image::ImageFormat::Png)
                                    .is_ok()
                                {
                                    let fname = format!(
                                        "screenshot_{}.png",
                                        Local::now().format("%Y%m%d_%H%M%S")
                                    );
                                    return ClipboardContent::Image {
                                        filename: fname,
                                        bytes: png_out,
                                    };
                                }
                            }
                            let fname = format!(
                                "screenshot_{}.bmp",
                                Local::now().format("%Y%m%d_%H%M%S")
                            );
                            return ClipboardContent::Image {
                                filename: fname,
                                bytes: bmp,
                            };
                        }
                        return ClipboardContent::Empty;
                    }
                    if !ptr.is_null() {
                        GlobalUnlock(hmem);
                    }
                }
            }

            // 4. Fallback: Unicode text
            if IsClipboardFormatAvailable(CF_UNICODETEXT) != 0 {
                let hmem = GetClipboardData(CF_UNICODETEXT);
                if !hmem.is_null() {
                    let size = GlobalSize(hmem);
                    let ptr = GlobalLock(hmem) as *const u16;
                    if !ptr.is_null() && size >= 2 {
                        let max_units = size / 2;
                        let units = slice::from_raw_parts(ptr, max_units);
                        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
                        let text = String::from_utf16_lossy(&units[..end]);
                        GlobalUnlock(hmem);
                        CloseClipboard();
                        if !text.is_empty() {
                            return ClipboardContent::Text(text);
                        }
                        return ClipboardContent::Empty;
                    }
                    if !ptr.is_null() {
                        GlobalUnlock(hmem);
                    }
                }
            }

            CloseClipboard();
            ClipboardContent::Empty
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_vietnamese_and_normalizes_crlf() {
        let wide = encode_utf16_nul("Xin chào\nEChat 🔐");
        let decoded = String::from_utf16(&wide[..wide.len() - 1]).unwrap();
        assert_eq!(decoded, "Xin chào\r\nEChat 🔐");
        assert_eq!(*wide.last().unwrap(), 0);
    }

    #[test]
    fn dib_to_bmp_prepends_valid_header() {
        // Minimal 40-byte BITMAPINFOHEADER (24-bit BI_RGB) + 4 bytes dummy pixel data
        let mut dib = vec![0u8; 44];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes()); // biSize
        dib[14..16].copy_from_slice(&24u16.to_le_bytes()); // biBitCount
        let bmp = dib_to_bmp(&dib).expect("valid bmp");
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(
            u32::from_le_bytes([bmp[2], bmp[3], bmp[4], bmp[5]]),
            (14 + 44) as u32
        );
        assert_eq!(
            u32::from_le_bytes([bmp[10], bmp[11], bmp[12], bmp[13]]),
            54u32
        );
    }
}
