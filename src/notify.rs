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

/// Native Windows desktop notification sender using Win32 `Shell_NotifyIconW` (`NIF_INFO`),
/// which displays modern Windows 10/11 Toast banners in the bottom-right corner & Action Center
/// with zero external runtime dependencies and zero PowerShell process spawns.
pub struct Notifier {
    tx: Option<Sender<NotifyCmd>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Notifier {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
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
        #[cfg(not(windows))]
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

#[cfg(windows)]
mod win {
    use super::NotifyCmd;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::{null, null_mut};
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::time::Duration;

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hicon = *mut c_void;
    type Hcursor = *mut c_void;
    type Hbrush = *mut c_void;
    type Hmenu = *mut c_void;
    type Lresult = isize;
    type Wparam = usize;
    type Lparam = isize;
    type WndProc = unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult;

    const HWND_MESSAGE: Hwnd = (-3isize) as Hwnd;
    const NIM_ADD: u32 = 0x0000_0000;
    const NIM_MODIFY: u32 = 0x0000_0001;
    const NIM_DELETE: u32 = 0x0000_0002;

    const NIF_ICON: u32 = 0x0000_0002;
    const NIF_TIP: u32 = 0x0000_0004;
    const NIF_INFO: u32 = 0x0000_0010;

    const NIIF_INFO: u32 = 0x0000_0001;
    const NIIF_USER: u32 = 0x0000_0004;
    const NIIF_NOSOUND: u32 = 0x0000_0010;
    const NIIF_LARGE_ICON: u32 = 0x0000_0020;

    const IDI_APPLICATION: *const u16 = 32512usize as *const u16;
    const IDI_ECHAT_EMBEDDED: *const u16 = 1usize as *const u16;
    const PM_REMOVE: u32 = 0x0001;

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

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
        fn GetConsoleWindow() -> Hwnd;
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
        fn IsIconic(h_wnd: Hwnd) -> i32;
        fn IsWindowVisible(h_wnd: Hwnd) -> i32;
        fn FlashWindowEx(pfwi: *const FlashWInfo) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NotifyIconDataW) -> i32;
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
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

    fn flash_console_taskbar() {
        unsafe {
            let hwnd = GetConsoleWindow();
            if !hwnd.is_null() && IsWindowVisible(hwnd) != 0 && GetForegroundWindow() != hwnd {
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
            if hwnd.is_null() {
                // Drain channel until shutdown if window creation failed
                while let Ok(cmd) = rx.recv() {
                    if matches!(cmd, NotifyCmd::Shutdown) {
                        break;
                    }
                }
                return;
            }

            let embedded_icon = LoadIconW(h_instance, IDI_ECHAT_EMBEDDED);
            let has_custom_icon = !embedded_icon.is_null();
            let icon = if has_custom_icon {
                embedded_icon
            } else {
                LoadIconW(null_mut(), IDI_APPLICATION)
            };
            let mut icon_added = false;
            let mut nid: NotifyIconDataW = zeroed();
            nid.cb_size = size_of::<NotifyIconDataW>() as u32;
            nid.h_wnd = hwnd;
            nid.u_id = 1;
            nid.h_icon = icon;
            nid.h_balloon_icon = icon;
            nid.sz_tip = to_wide_fixed::<128>("EChat");

            loop {
                pump_messages(hwnd);
                match rx.recv_timeout(Duration::from_millis(120)) {
                    Ok(NotifyCmd::Show { title, body, sound }) => {
                        if !icon_added {
                            nid.u_flags = NIF_ICON | NIF_TIP;
                            if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                                icon_added = true;
                            }
                        }
                        if icon_added {
                            nid.u_flags = NIF_ICON | NIF_TIP | NIF_INFO;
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
                            flash_console_taskbar();
                        }
                    }
                    Ok(NotifyCmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                        break;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }

            if icon_added {
                Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            DestroyWindow(hwnd);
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
