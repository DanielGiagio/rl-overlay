use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};

use rl_core::{TargetRect, TargetSpec, TargetState, Win32Event};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, ClientToScreen, GetStockObject};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_F2,
};
use windows::Win32::UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, FindWindowW, GCLP_HBRBACKGROUND, GWL_EXSTYLE, GetClientRect,
    GetForegroundWindow, GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId, IsIconic,
    IsWindow, KillTimer, MSG, SetClassLongPtrW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_HOTKEY, WM_TIMER, WS_EX_LAYERED,
    WS_EX_TRANSPARENT,
};
use windows::core::PCWSTR;

const HOTKEY_TOGGLE_ID: i32 = 1;
const OBJID_WINDOW_ID: i32 = 0;

/// Handle returned to the app so it can snap focus back to the game when closing the F2 menu.
#[derive(Clone)]
pub struct TrackerHandle {
    target_hwnd: Arc<AtomicIsize>,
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
    on_event: impl Fn(Win32Event) + Send + 'static,
) -> TrackerHandle {
    let shared_hwnd = Arc::new(AtomicIsize::new(0));
    let handle = TrackerHandle {
        target_hwnd: Arc::clone(&shared_hwnd),
    };

    std::thread::Builder::new()
        .name("rl-win32-tracker".into())
        .spawn(move || run_message_loop(target, shared_hwnd, Box::new(on_event)))
        .expect("failed to spawn Win32 tracker thread");

    handle
}

fn run_message_loop(
    target: TargetSpec,
    shared_hwnd: Arc<AtomicIsize>,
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
        if let Err(err) = RegisterHotKey(None, HOTKEY_TOGGLE_ID, MOD_NOREPEAT, VK_F2.0 as u32) {
            eprintln!("Warning: could not register F2 hotkey: {err}");
        }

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
                    TRACKER.with(|cell| {
                        if let Some(state) = cell.borrow().as_ref() {
                            (state.on_event)(Win32Event::ToggleInteractive);
                        }
                    });
                }
                WM_TIMER => refresh_target(),
                _ => {}
            }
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
        state.shared_hwnd.store(
            hwnd.map(|h| h.0 as isize).unwrap_or(0),
            Ordering::Relaxed,
        );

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

        // Keep overlay visible when either the game OR our own overlay (F2 menu) is focused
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
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe {
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let next = if passthrough {
            ex_style | WS_EX_LAYERED.0 as isize | WS_EX_TRANSPARENT.0 as isize
        } else {
            (ex_style | WS_EX_LAYERED.0 as isize) & !(WS_EX_TRANSPARENT.0 as isize)
        };
        if next != ex_style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        }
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