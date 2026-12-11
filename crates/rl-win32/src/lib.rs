use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use rl_core::{TargetRect, TargetSpec, TargetState, ToggleHotkey, Win32Event};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, HANDLE, HWND, LPARAM,
    LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, ClientToScreen, GetStockObject};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::Shell::{
    FOLDERID_Documents, KF_FLAG_DEFAULT, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NOTIFYICONDATAW, SHGetKnownFolderPath, Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, FindWindowW, GCLP_HBRBACKGROUND, GWL_EXSTYLE, GetClientRect,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowThreadProcessId, HICON, HWND_NOTOPMOST, HWND_TOPMOST, IDI_APPLICATION, IMAGE_ICON,
    IsIconic, IsWindow, KillTimer, LR_SHARED, LoadIconW, LoadImageW, MF_SEPARATOR, MF_STRING, MSG,
    PostMessageW, PostThreadMessageW, RegisterClassW, SM_CXSCREEN, SM_CXSMICON, SM_CYSCREEN,
    SM_CYSMICON, SW_SHOWNORMAL, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetClassLongPtrW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP,
    WM_COMMAND, WM_CONTEXTMENU, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_QUIT,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
};
use windows::core::PCWSTR;

const HOTKEY_TOGGLE_ID: i32 = 1;
const OBJID_WINDOW_ID: i32 = 0;
const TRAY_ICON_ID: u32 = 1;
const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_APP_SET_HOTKEY: u32 = WM_APP + 2;

const IDM_OPEN_MENU: usize = 1001;
const IDM_SYNC_NOW: usize = 1002;
const IDM_OPEN_FOLDER: usize = 1003;
const IDM_QUIT: usize = 1004;

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "RLOverlay";

/// Handle returned to the app so it can snap focus back to the game, rebind the hotkey live,
/// and cleanly tear down the tray icon on exit.
#[derive(Clone)]
pub struct TrackerHandle {
    target_hwnd: Arc<AtomicIsize>,
    thread_id: Arc<AtomicU32>,
}

impl TrackerHandle {
    pub fn focus_target(&self) {
        let raw = self.target_hwnd.load(Ordering::Relaxed);
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
    }

    pub fn set_hotkey(&self, hotkey: ToggleHotkey) {
        let tid = self.thread_id.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(
                    tid,
                    WM_APP_SET_HOTKEY,
                    WPARAM(hotkey.vk_code() as usize),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn shutdown(&self) {
        let tid = self.thread_id.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

struct TrackerState {
    class_wide: Option<Vec<u16>>,
    target_hwnd: Option<HWND>,
    shared_hwnd: Arc<AtomicIsize>,
    last_emitted: Option<TargetState>,
    on_event: Box<dyn Fn(Win32Event) + Send>,
}

thread_local! {
    static TRACKER: RefCell<Option<TrackerState>> = const { RefCell::new(None) };
}

pub fn spawn_tracker(
    target: TargetSpec,
    initial_hotkey: ToggleHotkey,
    on_event: impl Fn(Win32Event) + Send + 'static,
) -> TrackerHandle {
    let shared_hwnd = Arc::new(AtomicIsize::new(0));
    let thread_id = Arc::new(AtomicU32::new(0));
    let handle = TrackerHandle {
        target_hwnd: Arc::clone(&shared_hwnd),
        thread_id: Arc::clone(&thread_id),
    };

    std::thread::Builder::new()
        .name("rl-win32-tracker".into())
        .spawn(move || {
            run_message_loop(
                target,
                initial_hotkey,
                shared_hwnd,
                thread_id,
                Box::new(on_event),
            )
        })
        .expect("failed to spawn Win32 tracker thread");

    handle
}

fn emit_event(event: Win32Event) {
    TRACKER.with(|cell| {
        if let Some(state) = cell.borrow().as_ref() {
            (state.on_event)(event);
        }
    });
}

fn run_message_loop(
    target: TargetSpec,
    initial_hotkey: ToggleHotkey,
    shared_hwnd: Arc<AtomicIsize>,
    shared_thread_id: Arc<AtomicU32>,
    on_event: Box<dyn Fn(Win32Event) + Send>,
) {
    let class_wide = target.class_name().map(to_wide_null);

    TRACKER.with(|cell| {
        *cell.borrow_mut() = Some(TrackerState {
            class_wide,
            target_hwnd: None,
            shared_hwnd,
            last_emitted: None,
            on_event,
        });
    });

    unsafe {
        shared_thread_id.store(GetCurrentThreadId(), Ordering::Release);

        let mut current_hotkey_vk: Option<u32> = None;
        if let Err(err) = RegisterHotKey(
            None,
            HOTKEY_TOGGLE_ID,
            MOD_NOREPEAT,
            initial_hotkey.vk_code(),
        ) {
            eprintln!(
                "Warning: could not register {} hotkey: {err}",
                initial_hotkey.label()
            );
        } else {
            current_hotkey_vk = Some(initial_hotkey.vk_code());
        }

        let tray_hwnd = create_tray_window();
        let tray_nid = tray_hwnd.and_then(|hwnd| add_tray_icon(hwnd));

        let mut hooks = Vec::new();
        let mut timer_id = 0usize;

        if target != TargetSpec::Mock {
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            // Focus and minimize/restore changes
            hooks.push(SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_MINIMIZEEND,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            ));
            // Target window moved or resized
            hooks.push(SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            ));
            // Target window closed
            hooks.push(SetWinEventHook(
                EVENT_OBJECT_DESTROY,
                EVENT_OBJECT_DESTROY,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            ));

            // 1-second low-cost timer strictly to detect when the game launches
            timer_id = SetTimer(None, 0, 1000, None);
            refresh_target();
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            match msg.message {
                WM_HOTKEY if msg.wParam.0 as i32 == HOTKEY_TOGGLE_ID => {
                    emit_event(Win32Event::ToggleInteractive);
                }
                WM_APP_SET_HOTKEY => {
                    let new_vk = msg.wParam.0 as u32;
                    let _ = UnregisterHotKey(None, HOTKEY_TOGGLE_ID);
                    if let Err(err) = RegisterHotKey(None, HOTKEY_TOGGLE_ID, MOD_NOREPEAT, new_vk) {
                        eprintln!("Warning: could not rebind hotkey (vk 0x{new_vk:X}): {err}");
                        if let Some(prev_vk) = current_hotkey_vk {
                            let _ = RegisterHotKey(None, HOTKEY_TOGGLE_ID, MOD_NOREPEAT, prev_vk);
                        }
                    } else {
                        current_hotkey_vk = Some(new_vk);
                    }
                }
                WM_TIMER if msg.hwnd.is_invalid() => refresh_target(),
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }

        if let Some(nid) = tray_nid {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
        if let Some(hwnd) = tray_hwnd {
            let _ = DestroyWindow(hwnd);
        }
        if timer_id != 0 {
            let _ = KillTimer(None, timer_id);
        }
        for hook in hooks {
            if !hook.is_invalid() {
                let _ = UnhookWinEvent(hook);
            }
        }
        let _ = UnregisterHotKey(None, HOTKEY_TOGGLE_ID);
    }
}

unsafe fn create_tray_window() -> Option<HWND> {
    let class_name = to_wide_null("RLOverlayTrayWindow");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(tray_wnd_proc),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
        .ok()?;
        (!hwnd.is_invalid()).then_some(hwnd)
    }
}

unsafe fn add_tray_icon(hwnd: HWND) -> Option<NOTIFYICONDATAW> {
    let mut tip = [0u16; 128];
    for (dst, src) in tip.iter_mut().zip(
        "Deenoh's RL Overlay"
            .encode_utf16()
            .chain(std::iter::once(0)),
    ) {
        *dst = src;
    }

    let icon = unsafe {
        GetModuleHandleW(None)
            .ok()
            .and_then(|hmod| {
                let cx = GetSystemMetrics(SM_CXSMICON);
                let cy = GetSystemMetrics(SM_CYSMICON);
                LoadImageW(
                    Some(hmod.into()),
                    PCWSTR(std::ptr::without_provenance::<u16>(1)),
                    IMAGE_ICON,
                    cx,
                    cy,
                    LR_SHARED,
                )
                .ok()
                .map(|h| HICON(h.0))
            })
            .or_else(|| LoadIconW(None, IDI_APPLICATION).ok())
            .unwrap_or_default()
    };
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: icon,
        szTip: tip,
        ..Default::default()
    };

    unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool().then_some(nid) }
}

unsafe fn show_tray_context_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };

        let open_label = to_wide_null("Open Controls");
        let sync_label = to_wide_null("Sync Replays Now");
        let folder_label = to_wide_null("Open Replays Folder");
        let quit_label = to_wide_null("Quit Deenoh's RL Overlay");

        let _ = AppendMenuW(menu, MF_STRING, IDM_OPEN_MENU, PCWSTR(open_label.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, IDM_SYNC_NOW, PCWSTR(sync_label.as_ptr()));
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            IDM_OPEN_FOLDER,
            PCWSTR(folder_label.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, IDM_QUIT, PCWSTR(quit_label.as_ptr()));

        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
                pt.x,
                pt.y,
                None,
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        }

        let _ = DestroyMenu(menu);
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_TRAY => {
            let mouse_msg = (lparam.0 & 0xFFFF) as u32;
            match mouse_msg {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => emit_event(Win32Event::TrayOpenMenu),
                WM_RBUTTONUP | WM_CONTEXTMENU => unsafe { show_tray_context_menu(hwnd) },
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            match wparam.0 & 0xFFFF {
                IDM_OPEN_MENU => emit_event(Win32Event::TrayOpenMenu),
                IDM_SYNC_NOW => emit_event(Win32Event::TraySyncNow),
                IDM_OPEN_FOLDER => emit_event(Win32Event::TrayOpenReplaysFolder),
                IDM_QUIT => emit_event(Win32Event::TrayQuit),
                _ => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    // Ignore child controls and cursor-move noise on location/destroy events
    if (event == EVENT_OBJECT_LOCATIONCHANGE || event == EVENT_OBJECT_DESTROY)
        && id_object != OBJID_WINDOW_ID
    {
        return;
    }

    let should_refresh = TRACKER.with(|cell| {
        let borrow = cell.borrow();
        let Some(state) = borrow.as_ref() else {
            return false;
        };
        if event == EVENT_SYSTEM_FOREGROUND {
            return true;
        }
        state.target_hwnd == Some(hwnd)
    });

    if should_refresh {
        refresh_target();
    }
}

fn refresh_target() {
    TRACKER.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(state) = borrow.as_mut() else {
            return;
        };
        let Some(class_wide) = state.class_wide.as_ref() else {
            return;
        };

        // Re-acquire HWND only if we don't have one or the window closed
        let valid_hwnd = state
            .target_hwnd
            .filter(|&h| unsafe { IsWindow(Some(h)).as_bool() });

        let hwnd = valid_hwnd.or_else(|| unsafe {
            FindWindowW(PCWSTR(class_wide.as_ptr()), PCWSTR::null())
                .ok()
                .filter(|h| !h.is_invalid())
        });

        state.target_hwnd = hwnd;
        state
            .shared_hwnd
            .store(hwnd.map(|h| h.0 as isize).unwrap_or(0), Ordering::Relaxed);

        let next = hwnd.and_then(query_target_state);
        if next != state.last_emitted {
            state.last_emitted = next;
            (state.on_event)(Win32Event::TargetChanged(next));
        }
    });
}

fn query_target_state(hwnd: HWND) -> Option<TargetState> {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            return None;
        }

        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client).ok()?;
        let width = client.right - client.left;
        let height = client.bottom - client.top;
        if width <= 0 || height <= 0 {
            return None;
        }

        let mut top_left = POINT { x: 0, y: 0 };
        if !ClientToScreen(hwnd, &mut top_left).as_bool() {
            return None;
        }

        let dpi = GetDpiForWindow(hwnd);
        let dpi_scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };

        // Keep overlay visible when either the game OR our own overlay menu is focused
        let fg = GetForegroundWindow();
        let mut fg_pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        let is_focused = fg == hwnd || fg_pid == std::process::id();

        Some(TargetState {
            rect: TargetRect {
                x: top_left.x,
                y: top_left.y,
                width,
                height,
                dpi_scale,
            },
            is_focused,
        })
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Replaces the default white GDI brush with black (transparent under DWM).
pub fn init_overlay_window(raw_hwnd: isize) {
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe {
        let black_brush = GetStockObject(BLACK_BRUSH);
        SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, black_brush.0 as isize);
    }
}

/// Toggles ONLY WS_EX_TRANSPARENT while keeping WS_EX_LAYERED intact so DWM
/// never tears down the transparent surface and repaints it white.
pub fn set_click_through(raw_hwnd: isize, passthrough: bool) {
    set_click_through_ex(raw_hwnd, passthrough, true);
}

/// Toggles click-through and optional `WS_EX_NOACTIVATE` while keeping `WS_EX_LAYERED` intact.
/// Keeping `no_activate = true` when interactive over Rocket League allows mouse clicks and
/// dragging without stealing foreground focus, so Rocket League never mutes game audio.
pub fn set_click_through_ex(raw_hwnd: isize, passthrough: bool, no_activate: bool) {
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe {
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let mut next = ex_style | WS_EX_LAYERED.0 as isize;
        if passthrough {
            next |= WS_EX_TRANSPARENT.0 as isize | WS_EX_NOACTIVATE.0 as isize;
        } else {
            next &= !(WS_EX_TRANSPARENT.0 as isize);
            if no_activate {
                next |= WS_EX_NOACTIVATE.0 as isize;
            } else {
                next &= !(WS_EX_NOACTIVATE.0 as isize);
            }
        }
        if next != ex_style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

/// Switches between `HWND_TOPMOST` (in-game overlay) and `HWND_NOTOPMOST` (standalone tray
/// window) via `SetWindowPos` directly, avoiding `winit`'s `WindowLevel` command which rebuilds
/// `GWL_EXSTYLE` from cached `WindowFlags` and re-applies `WS_EX_TRANSPARENT`.
pub fn set_always_on_top(raw_hwnd: isize, topmost: bool) {
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut c_void);
    let insert_after = if topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

pub fn focus_window(raw_hwnd: isize) {
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// Returns Windows' active `Documents` Known Folder (`FOLDERID_Documents`),
/// matching the exact path Rocket League (UE3) uses for `My Games\Rocket League`.
pub fn documents_dir() -> Option<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as *const c_void));
        path.filter(|p| !p.as_os_str().is_empty())
    }
}

/// Checks whether `RLOverlay` is registered under `HKCU\...\Run`.
pub fn is_start_with_windows_enabled() -> bool {
    let subkey = to_wide_null(RUN_SUBKEY);
    let value_name = to_wide_null(RUN_VALUE_NAME);
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let exists =
            RegQueryValueExW(hkey, PCWSTR(value_name.as_ptr()), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

/// Registers or removes the current executable under `HKCU\...\Run` so the overlay can
/// start automatically with Windows.
pub fn set_start_with_windows(enabled: bool) -> Result<(), String> {
    let subkey = to_wide_null(RUN_SUBKEY);
    let value_name = to_wide_null(RUN_VALUE_NAME);
    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("failed to open Windows startup key: {e}"))?;

        let result = if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("failed to resolve current exe path: {e}"))?;
            let command = format!("\"{}\"", exe.display());
            let wide = to_wide_null(&command);
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                Some(0),
                REG_SZ,
                Some(bytes),
            )
            .ok()
            .map_err(|e| format!("failed to enable startup entry: {e}"))
        } else {
            let err = RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr()));
            if err.is_ok() || err == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!("failed to remove startup entry: {:?}", err))
            }
        };

        let _ = RegCloseKey(hkey);
        result
    }
}

/// Returns the current Windows local timezone offset from UTC in seconds
/// (e.g., `-18000` for EST / UTC-5).
pub fn local_utc_offset_secs() -> i64 {
    unsafe {
        let mut tzi = TIME_ZONE_INFORMATION::default();
        let state = GetTimeZoneInformation(&mut tzi);
        let extra_bias = match state {
            1 => tzi.StandardBias,
            2 => tzi.DaylightBias,
            _ => 0,
        };
        // Windows Bias is defined as UTC = local + Bias (in minutes).
        -((tzi.Bias + extra_bias) as i64) * 60
    }
}

/// Returns the primary monitor's logical size `(width, height - 1)` for full-screen
/// drag bounds when the menu is opened from the system tray before Rocket League launches.
pub fn primary_logical_screen_size() -> Option<(f32, f32)> {
    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN);
        if w <= 0 || h <= 0 {
            return None;
        }
        let dpi = GetDpiForSystem();
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        Some((w as f32 / scale, (h as f32 / scale - 1.0).max(1.0)))
    }
}

/// Process-lifetime guard backed by a named Windows mutex so launching `deenohs-overlay.exe` twice
/// cannot create duplicate tray icons or race on settings/replay files.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Attempts to acquire the per-session single-instance mutex.
/// Returns `None` if another instance of the overlay is already running.
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    let name = to_wide_null(r"Local\DeenohRLOverlaySingleInstance");
    unsafe {
        let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr())).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return None;
        }
        Some(SingleInstanceGuard { handle })
    }
}

/// Validates that `url` is a clean `https://` URL pointing strictly to an Epic Games domain
/// (`epicgames.com` or `*.epicgames.com`), rejecting userinfo (`@`), whitespace, and control chars.
pub fn is_valid_epic_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty() || url.len() > 2048 {
        return false;
    }
    if url.chars().any(|c| {
        c.is_control()
            || c.is_whitespace()
            || matches!(c, '"' | '\'' | '<' | '>' | '\\' | '^' | '|' | '`')
    }) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    host == "epicgames.com" || host.ends_with(".epicgames.com")
}

/// Opens a validated Epic Games `https://` URL directly via `ShellExecuteW` (never `cmd.exe`).
pub fn open_epic_https_url(url: &str) -> bool {
    if !is_valid_epic_https_url(url) {
        return false;
    }
    let verb = to_wide_null("open");
    let target = to_wide_null(url);
    unsafe {
        let res = ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        (res.0 as usize) > 32
    }
}

/// Opens an existing local directory in Windows Explorer via `ShellExecuteW("explore", ...)`.
/// Refuses non-directories so tampered paths or Explorer switches cannot be executed.
pub fn open_directory(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let Some(path_str) = dir.to_str() else {
        return false;
    };
    let verb = to_wide_null("explore");
    let target = to_wide_null(path_str);
    unsafe {
        let res = ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        (res.0 as usize) > 32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epic_https_url_validator_blocks_injection_and_spoofing() {
        assert!(is_valid_epic_https_url(
            "https://www.epicgames.com/activate?userCode=ABCD-EFGH"
        ));
        assert!(is_valid_epic_https_url("https://epicgames.com/id/login"));

        assert!(!is_valid_epic_https_url(
            "http://www.epicgames.com/activate"
        ));
        assert!(!is_valid_epic_https_url(
            "https://www.epicgames.com/activate?a=1|calc"
        ));
        assert!(!is_valid_epic_https_url(
            "https://www.epicgames.com/activate \"& calc.exe"
        ));
        assert!(!is_valid_epic_https_url(
            "https://epicgames.com@evil.example/activate"
        ));
        assert!(!is_valid_epic_https_url(
            "https://notepicgames.com/activate"
        ));
        assert!(!is_valid_epic_https_url("file:///C:/Windows/System32"));
    }
}
