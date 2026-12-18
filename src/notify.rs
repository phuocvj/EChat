use std::sync::mpsc::{self, Sender};
use std::thread;

#[derive(Debug)]
enum NotifyCmd {
    Show {
        title: String,
        body: String,
        sound: bool,
    },
    Shutdown,
}

/// Modern native desktop notification sender powered by Tauri's `tauri-winrt-notification`
/// (WinRT Fluent Toast with EChat circular icon, action button & click-to-focus),
/// with automatic clickable Win32 `Shell_NotifyIconW` fallback.
pub struct Notifier {
    tx: Option<Sender<NotifyCmd>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Notifier {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            win::capture_host_window();
            let (tx, rx) = mpsc::channel::<NotifyCmd>();
            let handle = thread::Builder::new()
                .name("echat-notify".to_string())
                .spawn(move || win::worker_loop(rx))
                .ok();
            Self {
                tx: Some(tx),
                handle,
            }
        }
        #[cfg(target_os = "macos")]
        {
            let (tx, rx) = mpsc::channel::<NotifyCmd>();
            let handle = thread::Builder::new()
                .name("echat-notify".to_string())
                .spawn(move || macos::worker_loop(rx))
                .ok();
            Self {
                tx: Some(tx),
                handle,
            }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            Self {
                tx: None,
                handle: None,
            }
        }
    }

    pub fn send(&self, title: impl Into<String>, body: impl Into<String>, sound: bool) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(NotifyCmd::Show {
                title: title.into(),
                body: body.into(),
                sound,
            });
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(NotifyCmd::Shutdown);
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Notifier {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Captures the active terminal/console window handle (`conhost.exe`, Windows Terminal, etc.)
/// while EChat is focused so clicking a notification can reliably restore & focus it later.
pub fn capture_host_window() {
    #[cfg(windows)]
    win::capture_host_window();
}

/// Returns `true` when EChat is running in the background (minimized, occluded, or unfocused).
/// Works reliably in BOTH Windows Terminal (`wt.exe`, via ANSI FocusLost/FocusGained)
/// AND classic `conhost.exe` / double-clicked `echat.exe` (via `GetForegroundWindow` + `IsIconic`).
pub fn is_window_in_background(terminal_focused: bool) -> bool {
    if !terminal_focused {
        return true;
    }
    #[cfg(windows)]
    {
        if win::is_visible_console_unfocused() {
            return true;
        }
    }
    false
}

#[cfg(target_os = "macos")]
mod macos {
    use super::NotifyCmd;
    use std::process::{Command, Stdio};
    use std::sync::mpsc::Receiver;

    const SCRIPT: &str = r#"
on run argv
    set nTitle to item 1 of argv
    set nBody to item 2 of argv
    set nSound to item 3 of argv
    if nSound is "1" then
        display notification nBody with title nTitle sound name "Glass"
    else
        display notification nBody with title nTitle
    end if
end run
"#;

    pub fn worker_loop(rx: Receiver<NotifyCmd>) {
        while let Ok(cmd) = rx.recv() {
            match cmd {
                NotifyCmd::Show { title, body, sound } => {
                    let clean_title = title
                        .strip_prefix("EChat • ")
                        .or_else(|| title.strip_prefix("EChat - "))
                        .map(|s| format!("EChat • {s}"))
                        .unwrap_or(title);
                    let _ = Command::new("/usr/bin/osascript")
                        .args(["-e", SCRIPT, &clean_title, &body, if sound { "1" } else { "0" }])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                NotifyCmd::Shutdown => break,
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use super::NotifyCmd;
    use crate::config::appdata_dir;
    use std::ffi::c_void;
    use std::fs;
    use std::mem::{size_of, zeroed};
    use std::path::{Path, PathBuf};
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::time::Duration;
    use tauri_winrt_notification::{Duration as ToastDuration, IconCrop, Sound, Toast};

    const EMBEDDED_ICON_PNG: &[u8] = include_bytes!("../assets/echat-icon.png");
    const ECHAT_AUMID: &str = "EChat.Desktop";

    static HOST_HWND: AtomicUsize = AtomicUsize::new(0);

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hicon = *mut c_void;
    type Hcursor = *mut c_void;
    type Hbrush = *mut c_void;
    type Hmenu = *mut c_void;
    type Hkey = *mut c_void;
    type Handle = *mut c_void;
    type Lresult = isize;
    type Wparam = usize;
    type Lparam = isize;
    type WndProc = unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult;
    type EnumWindowsProc = unsafe extern "system" fn(Hwnd, Lparam) -> i32;

    const HWND_MESSAGE: Hwnd = (-3isize) as Hwnd;
    const HWND_TOPMOST: Hwnd = (-1isize) as Hwnd;
    const HWND_NOTOPMOST: Hwnd = (-2isize) as Hwnd;

    const HKEY_CURRENT_USER: Hkey = 0x8000_0001usize as Hkey;
    const KEY_WRITE: u32 = 0x0002_0006;
    const REG_SZ: u32 = 1;

    const NIM_ADD: u32 = 0x0000_0000;
    const NIM_MODIFY: u32 = 0x0000_0001;
    const NIM_DELETE: u32 = 0x0000_0002;

    const NIF_MESSAGE: u32 = 0x0000_0001;
    const NIF_ICON: u32 = 0x0000_0002;
    const NIF_TIP: u32 = 0x0000_0004;
    const NIF_INFO: u32 = 0x0000_0010;

    const NIIF_INFO: u32 = 0x0000_0001;
    const NIIF_USER: u32 = 0x0000_0004;
    const NIIF_NOSOUND: u32 = 0x0000_0010;
    const NIIF_LARGE_ICON: u32 = 0x0000_0020;

    const WM_APP_TRAY: u32 = 0x8001;
    const WM_LBUTTONUP: isize = 0x0202;
    const WM_LBUTTONDBLCLK: isize = 0x0203;
    const NIN_BALLOONUSERCLICK: isize = 0x0405;

    const IDI_APPLICATION: *const u16 = 32512usize as *const u16;
    const IDI_ECHAT_EMBEDDED: *const u16 = 1usize as *const u16;
    const PM_REMOVE: u32 = 0x0001;

    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const GW_OWNER: u32 = 4;
    const ASFW_ANY: u32 = 0xFFFF_FFFF;

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;

    const FLASHW_TRAY: u32 = 0x0000_0002;
    const FLASHW_TIMERNOFG: u32 = 0x0000_000C;

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: Option<WndProc>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: Hicon,
        h_cursor: Hcursor,
        hbr_background: Hbrush,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    pub(super) struct NotifyIconDataW {
        cb_size: u32,
        h_wnd: Hwnd,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: Hicon,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: Guid,
        h_balloon_icon: Hicon,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: Wparam,
        l_param: Lparam,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    #[repr(C)]
    struct FlashWInfo {
        cb_size: u32,
        hwnd: Hwnd,
        dw_flags: u32,
        u_count: u32,
        dw_timeout: u32,
    }

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
        fn GetConsoleWindow() -> Hwnd;
        fn GetCurrentThreadId() -> u32;
        fn GetCurrentProcessId() -> u32;
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> Handle;
        fn Process32FirstW(h_snapshot: Handle, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: Handle, lppe: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(h_object: Handle) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            h_key: Hkey,
            lp_sub_key: *const u16,
            reserved: u32,
            lp_class: *const u16,
            dw_options: u32,
            sam_desired: u32,
            lp_security_attributes: *const c_void,
            phk_result: *mut Hkey,
            lpdw_disposition: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            h_key: Hkey,
            lp_value_name: *const u16,
            reserved: u32,
            dw_type: u32,
            lp_data: *const u8,
            cb_data: u32,
        ) -> i32;
        fn RegCloseKey(h_key: Hkey) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(lp_wnd_class: *const WndClassW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: Hwnd,
            h_menu: Hmenu,
            h_instance: Hinstance,
            lp_param: *mut c_void,
        ) -> Hwnd;
        fn DestroyWindow(h_wnd: Hwnd) -> i32;
        fn DefWindowProcW(h_wnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> Lresult;
        fn LoadIconW(h_instance: Hinstance, lp_icon_name: *const u16) -> Hicon;
        fn PeekMessageW(
            lp_msg: *mut Msg,
            h_wnd: Hwnd,
            w_msg_filter_min: u32,
            w_msg_filter_max: u32,
            w_remove_msg: u32,
        ) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> Lresult;
        fn GetForegroundWindow() -> Hwnd;
        fn SetForegroundWindow(h_wnd: Hwnd) -> i32;
        fn BringWindowToTop(h_wnd: Hwnd) -> i32;
        fn SetActiveWindow(h_wnd: Hwnd) -> Hwnd;
        fn ShowWindow(h_wnd: Hwnd, n_cmd_show: i32) -> i32;
        fn SetWindowPos(
            h_wnd: Hwnd,
            h_wnd_insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn IsWindow(h_wnd: Hwnd) -> i32;
        fn IsIconic(h_wnd: Hwnd) -> i32;
        fn IsWindowVisible(h_wnd: Hwnd) -> i32;
        fn GetWindow(h_wnd: Hwnd, u_cmd: u32) -> Hwnd;
        fn GetWindowThreadProcessId(h_wnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
        fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: i32) -> i32;
        fn AllowSetForegroundWindow(dw_process_id: u32) -> i32;
        fn EnumWindows(lp_enum_func: EnumWindowsProc, l_param: Lparam) -> i32;
        fn FlashWindowEx(pfwi: *const FlashWInfo) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NotifyIconDataW) -> i32;
        fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
        if msg == WM_APP_TRAY {
            let ev = l_param & 0xFFFF;
            if ev == NIN_BALLOONUSERCLICK || ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                bring_host_window_to_front();
                return 0;
            }
        }
        DefWindowProcW(hwnd, msg, w_param, l_param)
    }

    fn to_wide_fixed<const N: usize>(s: &str) -> [u16; N] {
        let mut buf = [0u16; N];
        let mut i = 0usize;
        for unit in s.encode_utf16() {
            if i + 1 >= N {
                break;
            }
            buf[i] = unit;
            i += 1;
        }
        buf[i] = 0;
        buf
    }

    fn to_wide_vec(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Captures the visible console or terminal host window currently hosting EChat.
    pub fn capture_host_window() {
        unsafe {
            let console = GetConsoleWindow();
            if !console.is_null() && IsWindowVisible(console) != 0 {
                HOST_HWND.store(console as usize, Ordering::Relaxed);
                return;
            }
            let fg = GetForegroundWindow();
            if !fg.is_null() && IsWindowVisible(fg) != 0 {
                HOST_HWND.store(fg as usize, Ordering::Relaxed);
            }
        }
    }

    struct AncestorSearch {
        pids: Vec<u32>,
        found: Hwnd,
    }

    unsafe extern "system" fn enum_ancestor_window(hwnd: Hwnd, l_param: Lparam) -> i32 {
        let state = &mut *(l_param as *mut AncestorSearch);
        if IsWindowVisible(hwnd) == 0 || !GetWindow(hwnd, GW_OWNER).is_null() {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if state.pids.contains(&pid) {
            state.found = hwnd;
            return 0;
        }
        1
    }

    fn find_ancestor_host_window() -> Hwnd {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                return null_mut();
            }
            let mut parent_map = std::collections::HashMap::<u32, u32>::new();
            let mut entry: ProcessEntry32W = zeroed();
            entry.dw_size = size_of::<ProcessEntry32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    parent_map.insert(entry.th32_process_id, entry.th32_parent_process_id);
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);

            let mut pids = Vec::new();
            let mut cur = GetCurrentProcessId();
            for _ in 0..8 {
                let Some(&ppid) = parent_map.get(&cur) else {
                    break;
                };
                if ppid == 0 || ppid == cur || pids.contains(&ppid) {
                    break;
                }
                pids.push(ppid);
                cur = ppid;
            }
            if pids.is_empty() {
                return null_mut();
            }

            let mut state = AncestorSearch {
                pids,
                found: null_mut(),
            };
            EnumWindows(enum_ancestor_window, &mut state as *mut AncestorSearch as Lparam);
            state.found
        }
    }

    fn resolve_host_window() -> Hwnd {
        unsafe {
            let saved = HOST_HWND.load(Ordering::Relaxed) as Hwnd;
            if !saved.is_null() && IsWindow(saved) != 0 {
                return saved;
            }
            let console = GetConsoleWindow();
            if !console.is_null() && IsWindowVisible(console) != 0 {
                return console;
            }
            let ancestor = find_ancestor_host_window();
            if !ancestor.is_null() && IsWindow(ancestor) != 0 {
                HOST_HWND.store(ancestor as usize, Ordering::Relaxed);
                return ancestor;
            }
            console
        }
    }

    /// Restores (if minimized) and brings the EChat terminal/console window to the foreground.
    pub fn bring_host_window_to_front() {
        unsafe {
            let hwnd = resolve_host_window();
            if hwnd.is_null() || IsWindow(hwnd) == 0 {
                return;
            }

            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            } else {
                ShowWindow(hwnd, SW_SHOW);
            }

            let fg = GetForegroundWindow();
            let fg_tid = if !fg.is_null() {
                GetWindowThreadProcessId(fg, null_mut())
            } else {
                0
            };
            let target_tid = GetWindowThreadProcessId(hwnd, null_mut());
            let cur_tid = GetCurrentThreadId();

            let attached_fg = fg_tid != 0 && fg_tid != cur_tid
                && AttachThreadInput(cur_tid, fg_tid, 1) != 0;
            let attached_target = target_tid != 0 && target_tid != cur_tid && target_tid != fg_tid
                && AttachThreadInput(cur_tid, target_tid, 1) != 0;

            AllowSetForegroundWindow(ASFW_ANY);
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
            SetActiveWindow(hwnd);

            if GetForegroundWindow() != hwnd {
                // Brief topmost toggle ensures visibility even under strict foreground lock
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                SetWindowPos(
                    hwnd,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                SetForegroundWindow(hwnd);
            }

            if attached_target {
                AttachThreadInput(cur_tid, target_tid, 0);
            }
            if attached_fg {
                AttachThreadInput(cur_tid, fg_tid, 0);
            }
        }
    }

    /// True if EChat runs in a visible classic console window (`conhost.exe`) that is currently
    /// minimized or not the foreground window. Returns `false` for Windows Terminal's hidden ConPTY
    /// window so we defer to ANSI FocusGained/FocusLost events there.
    pub fn is_visible_console_unfocused() -> bool {
        unsafe {
            let hwnd = GetConsoleWindow();
            if hwnd.is_null() {
                return false;
            }
            if IsWindowVisible(hwnd) == 0 {
                return false;
            }
            if IsIconic(hwnd) != 0 {
                return true;
            }
            GetForegroundWindow() != hwnd
        }
    }

    fn flash_host_taskbar() {
        unsafe {
            let hwnd = resolve_host_window();
            if !hwnd.is_null() && IsWindow(hwnd) != 0 && GetForegroundWindow() != hwnd {
                let info = FlashWInfo {
                    cb_size: size_of::<FlashWInfo>() as u32,
                    hwnd,
                    dw_flags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                    u_count: 3,
                    dw_timeout: 0,
                };
                FlashWindowEx(&info);
            }
        }
    }

    fn ensure_icon_png_cached() -> Option<PathBuf> {
        let dir = appdata_dir();
        fs::create_dir_all(&dir).ok()?;
        let path = dir.join("echat-icon.png");
        let needs_write = match fs::metadata(&path) {
            Ok(meta) => meta.len() != EMBEDDED_ICON_PNG.len() as u64,
            Err(_) => true,
        };
        if needs_write {
            fs::write(&path, EMBEDDED_ICON_PNG).ok()?;
        }
        Some(path)
    }

    fn reg_set_sz(hkey: Hkey, name: &str, value: &str) {
        unsafe {
            let w_name = to_wide_vec(name);
            let w_val = to_wide_vec(value);
            RegSetValueExW(
                hkey,
                w_name.as_ptr(),
                0,
                REG_SZ,
                w_val.as_ptr() as *const u8,
                (w_val.len() * 2) as u32,
            );
        }
    }

    /// Registers `HKCU\Software\Classes\AppUserModelId\EChat.Desktop` so WinRT Toasts show
    /// "EChat" + our black-and-white EChat icon without needing an installer or admin rights.
    fn register_echat_aumid(icon_path: Option<&Path>) -> bool {
        unsafe {
            let app_id = to_wide_vec(ECHAT_AUMID);
            let _ = SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr());

            let subkey = to_wide_vec(&format!(r"Software\Classes\AppUserModelId\{ECHAT_AUMID}"));
            let mut hkey: Hkey = null_mut();
            let status = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                null(),
                0,
                KEY_WRITE,
                null(),
                &mut hkey,
                null_mut(),
            );
            if status != 0 || hkey.is_null() {
                return false;
            }
            reg_set_sz(hkey, "DisplayName", "EChat");
            reg_set_sz(hkey, "IconBackgroundColor", "FF000000");
            if let Some(p) = icon_path {
                if let Some(s) = p.to_str() {
                    reg_set_sz(hkey, "IconUri", s);
                }
            }
            RegCloseKey(hkey);
            true
        }
    }

    fn show_tauri_winrt_toast(
        aumid: &str,
        icon_path: Option<&Path>,
        title: &str,
        body: &str,
        sound: bool,
    ) -> Result<(), String> {
        let clean_title = title
            .strip_prefix("EChat • ")
            .or_else(|| title.strip_prefix("EChat - "))
            .unwrap_or(title);

        let mut toast = Toast::new(aumid)
            .title(clean_title)
            .text1(body)
            .text2("🔐 Nhấn vào thông báo để mở EChat")
            .duration(ToastDuration::Short)
            .sound(if sound { Some(Sound::SMS) } else { None })
            .add_button("Mở EChat", "open")
            .on_activated(|_action| {
                bring_host_window_to_front();
                Ok(())
            });

        if let Some(path) = icon_path {
            if path.is_absolute() && path.exists() {
                toast = toast.icon(path, IconCrop::Circular, "EChat");
            }
        }

        toast.show().map_err(|e| format!("{e:?}"))
    }

    fn pump_messages(hwnd: Hwnd) {
        unsafe {
            let mut msg: Msg = zeroed();
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    pub fn worker_loop(rx: Receiver<NotifyCmd>) {
        let icon_path = ensure_icon_png_cached();
        let aumid_ready = register_echat_aumid(icon_path.as_deref());
        let preferred_aumid = if aumid_ready {
            ECHAT_AUMID
        } else {
            Toast::POWERSHELL_APP_ID
        };

        // Keep a lightweight hidden message window ready for the clickable Shell_NotifyIconW fallback
        unsafe {
            let h_instance = GetModuleHandleW(null());
            let class_name = to_wide_vec("EChatNotifyMsgWindow");
            let wc = WndClassW {
                style: 0,
                lpfn_wnd_proc: Some(wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance,
                h_icon: null_mut(),
                h_cursor: null_mut(),
                hbr_background: null_mut(),
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                h_instance,
                null_mut(),
            );

            let embedded_icon = LoadIconW(h_instance, IDI_ECHAT_EMBEDDED);
            let has_custom_icon = !embedded_icon.is_null();
            let icon = if has_custom_icon {
                embedded_icon
            } else {
                LoadIconW(null_mut(), IDI_APPLICATION)
            };

            let mut tray_added = false;
            let mut nid: NotifyIconDataW = zeroed();
            nid.cb_size = size_of::<NotifyIconDataW>() as u32;
            nid.h_wnd = hwnd;
            nid.u_id = 1;
            nid.u_callback_message = WM_APP_TRAY;
            nid.h_icon = icon;
            nid.h_balloon_icon = icon;
            nid.sz_tip = to_wide_fixed::<128>("EChat");

            loop {
                if !hwnd.is_null() {
                    pump_messages(hwnd);
                }
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(NotifyCmd::Show { title, body, sound }) => {
                        let shown = show_tauri_winrt_toast(
                            preferred_aumid,
                            icon_path.as_deref(),
                            &title,
                            &body,
                            sound,
                        )
                        .or_else(|_| {
                            if preferred_aumid != Toast::POWERSHELL_APP_ID {
                                show_tauri_winrt_toast(
                                    Toast::POWERSHELL_APP_ID,
                                    icon_path.as_deref(),
                                    &title,
                                    &body,
                                    sound,
                                )
                            } else {
                                Err(String::new())
                            }
                        })
                        .is_ok();

                        if !shown && !hwnd.is_null() {
                            if !tray_added {
                                nid.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                                if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                                    tray_added = true;
                                }
                            }
                            if tray_added {
                                nid.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_INFO;
                                nid.sz_info_title = to_wide_fixed::<64>(&title);
                                nid.sz_info = to_wide_fixed::<256>(&body);
                                let base_flag = if has_custom_icon {
                                    NIIF_USER | NIIF_LARGE_ICON
                                } else {
                                    NIIF_INFO
                                };
                                nid.dw_info_flags = if sound {
                                    base_flag
                                } else {
                                    base_flag | NIIF_NOSOUND
                                };
                                Shell_NotifyIconW(NIM_MODIFY, &nid);
                            }
                        }

                        flash_host_taskbar();
                    }
                    Ok(NotifyCmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                        break;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }

            if tray_added && !hwnd.is_null() {
                Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            if !hwnd.is_null() {
                DestroyWindow(hwnd);
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::win::NotifyIconDataW;

    #[test]
    fn notify_icon_data_w_matches_win64_abi_size() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<NotifyIconDataW>(), 976);
    }
}
