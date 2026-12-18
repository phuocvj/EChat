/// Initialize Windows 10/11 console for full UTF-8 Vietnamese text, 24-bit TrueColor,
/// and reliable emoji rendering (both Windows Terminal and classic Windows 10 `conhost.exe`).
pub fn init_utf8_and_emoji_console() {
    #[cfg(windows)]
    unsafe {
        use std::mem::{size_of, zeroed};
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Console::{
            GetConsoleMode, GetCurrentConsoleFontEx, GetStdHandle, SetConsoleCP, SetConsoleMode,
            SetConsoleOutputCP, SetCurrentConsoleFontEx, CONSOLE_FONT_INFOEX,
            ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_OUTPUT_HANDLE,
        };

        // 1. Force UTF-8 code page (65001) for both console output and input
        SetConsoleOutputCP(65001);
        SetConsoleCP(65001);

        let h_out = GetStdHandle(STD_OUTPUT_HANDLE);
        if h_out.is_null() || h_out == INVALID_HANDLE_VALUE {
            return;
        }

        // 2. Enable ANSI / Virtual Terminal processing (24-bit TrueColor & Unicode on Windows 10)
        let mut mode: u32 = 0;
        if GetConsoleMode(h_out, &mut mode) != 0 {
            let _ = SetConsoleMode(h_out, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        }

        // 3. On classic Windows 10 conhost.exe: if still using legacy Raster Font ("Terminal"),
        //    switch to a TrueType Unicode font ("Consolas") so Vietnamese diacritics and
        //    DirectWrite Segoe UI Emoji fallback render cleanly instead of "??" / tofu boxes.
        let mut font: CONSOLE_FONT_INFOEX = zeroed();
        font.cbSize = size_of::<CONSOLE_FONT_INFOEX>() as u32;
        if GetCurrentConsoleFontEx(h_out, 0, &mut font) != 0 {
            let end = font
                .FaceName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(font.FaceName.len());
            let current_name = String::from_utf16_lossy(&font.FaceName[..end]);
            let is_raster = current_name.trim().is_empty()
                || current_name.eq_ignore_ascii_case("Terminal")
                || current_name.eq_ignore_ascii_case("Raster Fonts");

            if is_raster {
                font.nFont = 0;
                if font.dwFontSize.Y < 14 {
                    font.dwFontSize.X = 0;
                    font.dwFontSize.Y = 16;
                }
                font.FontFamily = 54; // FF_MODERN | TMPF_TRUETYPE
                font.FontWeight = 400;
                font.FaceName = [0u16; 32];
                for (i, unit) in "Consolas".encode_utf16().enumerate().take(31) {
                    font.FaceName[i] = unit;
                }
                let _ = SetCurrentConsoleFontEx(h_out, 0, &mut font);
            }
        }
    }
}
