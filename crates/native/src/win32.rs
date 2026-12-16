//! The parts of Windows that winit does not cover: putting the window on a
//! screen edge and keeping it there, reserving room for it the way the taskbar
//! does, sliding it on and off, staying out of the way of full-screen programs,
//! and picking a colour off the screen.
//!
//! Positions here are real pixels counted down from the top left of the main
//! screen. Sizes in `Place` are points, scaled by each screen's own setting.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use edgemon_core::screen;
use edgemon_core::config::Area;
use edgemon_core::theme::Rgb;
use edgemon_core::Edge;
use raw_window_handle::RawWindowHandle;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmFlush, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_TRANSITIONS_FORCEDISABLED,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, GetDC, GetMonitorInfoW, GetPixel, ReleaseDC,
    CLR_INVALID, DISPLAY_DEVICEW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_ESCAPE, VK_LBUTTON,
};
use windows_sys::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_NEW, ABM_QUERYPOS,
    ABM_REMOVE, ABM_SETPOS, APPBARDATA,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::desktop::{Place, Placed, Seen, Show};
use crate::strip::Slide;

/// Nothing outside this module needs the usable part of the screen.
pub type Usable = ();

/// Space between the strip and the menu, and how far the menu moves as it
/// arrives. Points.
const BESIDE: f64 = 8.0;
const DRIFT: f64 = 14.0;
const ARRIVE: f32 = 0.18;
/// How far the strip moves when it cannot slide right off the screen. Points.
const NUDGE: f64 = 28.0;
/// A message number the shell sends the reserved strip; nothing needs it.
const APPBAR_MESSAGE: u32 = WM_APP + 71;

thread_local! {
    /// Where the docked strip belongs.
    static HOME: Cell<Option<Box4>> = const { Cell::new(None) };
    /// The window holding reserved room, and the room it asked for.
    static RESERVED: RefCell<Option<(isize, Option<Box4>)>> = const { RefCell::new(None) };
    /// The taskbar the room was asked of. A new one knows nothing about it.
    static SHELL: Cell<isize> = const { Cell::new(0) };
    /// The strip is out of the way of a full-screen program.
    static STOOD_ASIDE: Cell<bool> = const { Cell::new(false) };
    /// The strip is open but not yet brought on.
    static UNSEEN: Cell<bool> = const { Cell::new(false) };
}

/// The slide in progress; a newer one takes over from it.
static SLIDES: AtomicU64 = AtomicU64::new(0);
static MOVING: AtomicU64 = AtomicU64::new(0);

/// Left, top, right, bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Box4 {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Box4 {
    fn new(left: i32, top: i32, width: i32, height: i32) -> Self {
        Self { left, top, right: left + width, bottom: top + height }
    }

    pub fn width(self) -> i32 {
        self.right - self.left
    }

    pub fn height(self) -> i32 {
        self.bottom - self.top
    }

    fn from(rect: RECT) -> Self {
        Self { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom }
    }

    fn rect(self) -> RECT {
        RECT { left: self.left, top: self.top, right: self.right, bottom: self.bottom }
    }

    fn moved(self, x: i32, y: i32) -> Self {
        Self {
            left: self.left + x,
            top: self.top + y,
            right: self.right + x,
            bottom: self.bottom + y,
        }
    }

    fn area(self) -> Area {
        [self.left, self.top, self.width(), self.height()].map(|n| n as f32)
    }

    /// Whether this covers all of `other`.
    fn covers(self, other: Box4) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.right >= other.right
            && self.bottom >= other.bottom
    }
}

#[derive(Debug, Clone)]
struct Screen {
    name: String,
    all: Box4,
    /// Without the taskbar and anything else that reserves room.
    work: Box4,
    primary: bool,
    scale: f64,
    /// The glass, from the monitor's EDID.
    millimetres: Option<(u32, u32)>,
}

impl Screen {
    fn pixels(&self, points: f64) -> i32 {
        (points * self.scale).round() as i32
    }
}

/// The size of the glass on a display adapter's monitor. Windows keeps a copy
/// of each monitor's EDID in the registry, under the name in its device path.
fn millimetres(adapter: &[u16]) -> Option<(u32, u32)> {
    // SAFETY: the structure is sized as the call requires.
    let path = unsafe {
        let mut monitor: DISPLAY_DEVICEW = std::mem::zeroed();
        monitor.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        // 1 asks for the device path.
        if EnumDisplayDevicesW(adapter.as_ptr(), 0, &mut monitor, 1) == 0 {
            return None;
        }
        let end = monitor.DeviceID.iter().position(|c| *c == 0).unwrap_or(0);
        String::from_utf16_lossy(&monitor.DeviceID[..end])
    };
    // `\\?\DISPLAY#model#instance#{class}`
    let mut parts = path.split('#').skip(1);
    let (model, instance) = (parts.next()?, parts.next()?);
    let key = format!(
        "SYSTEM\\CurrentControlSet\\Enum\\DISPLAY\\{model}\\{instance}\\Device Parameters\0"
    );
    let key: Vec<u16> = key.encode_utf16().collect();
    let value: Vec<u16> = "EDID\0".encode_utf16().collect();
    let mut edid = [0u8; 512];
    let mut length = edid.len() as u32;
    // SAFETY: the names end in a zero, and the buffer's length goes with it.
    let answer = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            edid.as_mut_ptr().cast(),
            &mut length,
        )
    };
    (answer == 0).then(|| screen::edid_millimetres(&edid[..length as usize])).flatten()
}

unsafe extern "system" fn one_screen(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    list: LPARAM,
) -> i32 {
    // SAFETY: `list` is the vector `screens` passed in, and the structure is
    // sized as the call requires.
    unsafe {
        let list = &mut *(list as *mut Vec<Screen>);
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast()) != 0 {
            let end = info.szDevice.iter().position(|c| *c == 0).unwrap_or(info.szDevice.len());
            let device = String::from_utf16_lossy(&info.szDevice[..end]);
            let number = device.trim_start_matches(r"\\.\DISPLAY");
            let (mut x, mut y) = (96, 96);
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) != 0 {
                x = 96;
            }
            list.push(Screen {
                name: format!("Display {number}"),
                all: Box4::from(info.monitorInfo.rcMonitor),
                work: Box4::from(info.monitorInfo.rcWork),
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                scale: f64::from(x) / 96.0,
                millimetres: millimetres(&info.szDevice),
            });
        }
    }
    1
}

fn screens() -> Vec<Screen> {
    let mut list: Vec<Screen> = Vec::new();
    // SAFETY: the callback only runs during the call, while `list` is alive.
    unsafe {
        let list = (&mut list as *mut Vec<Screen>) as LPARAM;
        EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(one_screen), list);
    }
    list.sort_by(|a, b| a.name.len().cmp(&b.name.len()).then_with(|| a.name.cmp(&b.name)));
    list
}

fn describe(screens: &[Screen]) -> Vec<screen::Screen> {
    screens
        .iter()
        .map(|one| screen::Screen {
            name: one.name.clone(),
            pixels: (one.all.width().max(0) as u32, one.all.height().max(0) as u32),
            millimetres: one.millimetres,
            primary: one.primary,
        })
        .collect()
}

/// The screens there are now, and the one the window's middle is over.
pub fn look(window: &dyn iced::window::Window) -> Seen {
    let screens = screens();
    let under = handle(window).and_then(|window| {
        let mut at = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: the window is ours and the rectangle is ours to fill.
        if unsafe { GetWindowRect(window, &mut at) } == 0 {
            return None;
        }
        let (x, y) = ((at.left + at.right) / 2, (at.top + at.bottom) / 2);
        let over = |one: &&Screen| {
            (one.all.left..one.all.right).contains(&x) && (one.all.top..one.all.bottom).contains(&y)
        };
        screens.iter().find(over).map(|one| one.name.clone())
    });
    // SAFETY: only asks about a button.
    let held = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) } < 0;
    Seen { screens: describe(&screens), under, held }
}

/// The screen to go on, else the main one, and whether to fill it.
fn chosen<'a>(screens: &'a [Screen], place: &Place) -> Option<(&'a Screen, screen::Placement)> {
    let here = screens.iter().find(|screen| screen.primary).or_else(|| screens.first())?;
    let on = screen::place(
        &describe(screens),
        place.screen.as_deref(),
        Some(&here.name),
        &place.fill,
    );
    let one = screens
        .iter()
        .find(|screen| Some(screen.name.as_str()) == on.screen.as_deref())
        .unwrap_or(here);
    Some((one, on))
}

fn handle(window: &dyn iced::window::Window) -> Option<HWND> {
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

fn window_rect(window: HWND) -> Option<Box4> {
    // SAFETY: the rectangle is only read on success.
    unsafe {
        let mut rect: RECT = std::mem::zeroed();
        (GetWindowRect(window, &mut rect) != 0).then(|| Box4::from(rect))
    }
}

fn dwm<T>(window: HWND, attribute: i32, value: T) {
    // SAFETY: the value and its size are passed together. An older Windows
    // that does not know the attribute just says so.
    unsafe {
        DwmSetWindowAttribute(
            window,
            attribute as u32,
            (&value as *const T).cast(),
            std::mem::size_of::<T>() as u32,
        );
    }
}

/// What kind of window is being dressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The strip docked to an edge: no frame, never takes the keyboard.
    Docked,
    Floating,
    /// A whole screen: as a docked strip, without reserved room.
    Fill,
    /// A page of the menu, which can take the keyboard for choosing a key.
    Page,
}

/// Set a window's styles. winit's own choices are replaced, so this comes
/// after it has made the window and before the window is shown.
fn dress(window: HWND, kind: Kind) {
    let (frame, extra) = match kind {
        Kind::Docked | Kind::Fill => {
            (WS_POPUP, WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED)
        }
        Kind::Floating => (WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU, WS_EX_TOOLWINDOW | WS_EX_LAYERED),
        Kind::Page => (WS_POPUP, WS_EX_TOOLWINDOW | WS_EX_LAYERED),
    };
    // SAFETY: the window is ours and alive.
    unsafe {
        let visible = GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_VISIBLE;
        let topmost = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST;
        let style = frame | visible | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
        SetWindowLongPtrW(window, GWL_STYLE, style as isize);
        SetWindowLongPtrW(window, GWL_EXSTYLE, (extra | topmost) as isize);
        SetWindowPos(
            window,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
    // Our own slide is the only animation wanted.
    dwm(window, DWMWA_TRANSITIONS_FORCEDISABLED, 1i32);
    match kind {
        Kind::Docked | Kind::Fill => {
            dwm(window, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND);
            // No thin outline along the screen's edge.
            dwm(window, DWMWA_BORDER_COLOR, 0xFFFF_FFFEu32);
        }
        Kind::Page => {
            dwm(window, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
            dwm(window, DWMWA_BORDER_COLOR, 0xFFFF_FFFEu32);
        }
        Kind::Floating => {}
    }
}

fn alpha(window: HWND, value: u8) {
    // SAFETY: the window is ours; `dress` made it layered.
    unsafe { SetLayeredWindowAttributes(window, 0, value, LWA_ALPHA) };
}

fn set_rect(window: HWND, to: Box4, above: HWND) {
    // SAFETY: the window is ours. Moving to a screen with another scale makes
    // winit resize it, so it is put a second time.
    unsafe {
        for _ in 0..2 {
            if window_rect(window) == Some(to) && above.is_null() {
                break;
            }
            let order = if above.is_null() { SWP_NOZORDER } else { 0 };
            SetWindowPos(
                window,
                above,
                to.left,
                to.top,
                to.width(),
                to.height(),
                SWP_NOACTIVATE | order,
            );
        }
    }
}

// ----- Reserved room, as the taskbar has -------------------------------------

fn appbar(window: HWND) -> APPBARDATA {
    // SAFETY: zero is a valid starting value for every field.
    let mut data: APPBARDATA = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<APPBARDATA>() as u32;
    data.hWnd = window;
    data.uCallbackMessage = APPBAR_MESSAGE;
    data
}

fn side(edge: Edge) -> u32 {
    match edge {
        Edge::Left => ABE_LEFT,
        Edge::Top => ABE_TOP,
        Edge::Right => ABE_RIGHT,
        Edge::Bottom => ABE_BOTTOM,
    }
}

/// A strip `thickness` wide along `edge` of `area`, inside it.
fn along(area: Box4, edge: Edge, thickness: i32) -> Box4 {
    match edge {
        Edge::Left => Box4 { right: area.left + thickness, ..area },
        Edge::Right => Box4 { left: area.right - thickness, ..area },
        Edge::Top => Box4 { bottom: area.top + thickness, ..area },
        Edge::Bottom => Box4 { top: area.bottom - thickness, ..area },
    }
}

/// Ask for room along the edge and return where the strip goes. The shell
/// keeps it clear of the taskbar, and maximised windows clear of it.
fn reserve(window: HWND, screen: &Screen, edge: Edge, thickness: i32) -> Box4 {
    let key = window as isize;
    let class: Vec<u16> = "Shell_TrayWnd\0".encode_utf16().collect();
    // SAFETY: the name ends in a zero.
    let shell = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) } as isize;
    // Explorer restarting drops everything it was holding for others.
    if SHELL.replace(shell) != shell {
        RESERVED.set(None);
    }
    let held = RESERVED.with_borrow(|held| *held);
    if held.is_none_or(|(other, _)| other != key) {
        unreserve();
        // SAFETY: the structure describes our own window.
        unsafe { SHAppBarMessage(ABM_NEW, &mut appbar(window)) };
        RESERVED.set(Some((key, None)));
    }
    let mut data = appbar(window);
    data.uEdge = side(edge);
    data.rc = along(screen.all, edge, thickness).rect();
    // SAFETY: as above; the shell moves the rectangle clear of other bars.
    unsafe { SHAppBarMessage(ABM_QUERYPOS, &mut data) };
    // The shell only moves the near side, so the far one is set from it.
    let asked = Box4::from(data.rc);
    let wanted = match edge {
        Edge::Left => Box4 { right: asked.left + thickness, ..asked },
        Edge::Right => Box4 { left: asked.right - thickness, ..asked },
        Edge::Top => Box4 { bottom: asked.top + thickness, ..asked },
        Edge::Bottom => Box4 { top: asked.bottom - thickness, ..asked },
    };
    let last = RESERVED.with_borrow(|held| held.and_then(|(_, rect)| rect));
    if last != Some(wanted) {
        data.rc = wanted.rect();
        // SAFETY: as above.
        unsafe { SHAppBarMessage(ABM_SETPOS, &mut data) };
        RESERVED.set(Some((key, Some(wanted))));
    }
    wanted
}

/// Give the room back. Safe to call when none is held.
fn unreserve() {
    if let Some((window, _)) = RESERVED.take() {
        // SAFETY: the shell accepts the handle even if the window has gone.
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut appbar(window as HWND)) };
    }
}

/// Where a docked strip goes, taking or giving back its reserved room.
fn docked(window: HWND, screen: &Screen, place: &Place, keep_clear: bool) -> Box4 {
    let thickness = screen.pixels(f64::from(place.thickness));
    if keep_clear {
        reserve(window, screen, place.edge, thickness)
    } else {
        unreserve();
        along(screen.work, place.edge, thickness)
    }
}

// ----- What `desktop.rs` asks for --------------------------------------------

pub fn hide_from_dock() {}

/// The screens as Windows describes them, for a problem report.
pub fn describe_screens() -> Vec<String> {
    screens()
        .into_iter()
        .map(|screen| {
            let at = |b: Box4| format!("{}x{} at {},{}", b.width(), b.height(), b.left, b.top);
            let size = screen
                .millimetres
                .map_or("size not reported".into(), |(w, h)| format!("{w}x{h} mm"));
            format!(
                "{}: {}, usable {}, scale {:.0} %, {size}{}",
                screen.name,
                at(screen.all),
                at(screen.work),
                screen.scale * 100.0,
                if screen.primary { ", main" } else { "" },
            )
        })
        .collect()
}

/// Where the window is, as `[x, y, width, height]`.
pub fn frame_of(window: &dyn iced::window::Window) -> Option<[f64; 4]> {
    let rect = window_rect(handle(window)?)?;
    Some([rect.left, rect.top, rect.width(), rect.height()].map(f64::from))
}

/// Take the keyboard, after a press on the menu.
pub fn focus(window: &dyn iced::window::Window) {
    if let Some(window) = handle(window) {
        // SAFETY: the window is ours. Windows only allows this just after input.
        unsafe {
            // A filled screen's menu is in the window that otherwise never
            // takes the keyboard; `upkeep` leaves that as it is until closed.
            let extra = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(window, GWL_EXSTYLE, (extra & !WS_EX_NOACTIVATE) as isize);
            SetForegroundWindow(window)
        };
    }
}

/// Move the window into place and show it. Answers with the screens there are
/// and the one it went on. An `unseen` window is left see-through, for `slide`
/// to bring on.
pub fn place(window: &dyn iced::window::Window, place: &Place, unseen: bool) -> Placed {
    let screens = screens();
    let mut placed = Placed { screens: describe(&screens), ..Placed::default() };
    let (Some(window), Some((screen, on))) = (handle(window), chosen(&screens, place)) else {
        return placed;
    };
    placed.on = on;
    MOVING.store(0, Ordering::SeqCst);
    SLIDES.fetch_add(1, Ordering::SeqCst);
    UNSEEN.set(unseen);
    STOOD_ASIDE.set(false);
    if placed.on.fill {
        unreserve();
        dress(window, Kind::Fill);
        alpha(window, if unseen { 0 } else { 255 });
        HOME.set(Some(screen.all));
        set_rect(window, screen.all, HWND_TOPMOST);
    } else if place.docked {
        dress(window, Kind::Docked);
        alpha(window, if unseen { 0 } else { 255 });
        // Sliding on, the room is asked for at the end, so windows move once.
        let home = docked(window, screen, place, place.reserve && !unseen);
        HOME.set(Some(home));
        set_rect(window, home, HWND_TOPMOST);
    } else {
        unreserve();
        HOME.set(None);
        dress(window, Kind::Floating);
        alpha(window, 255);
        let (width, height) = place.floating;
        let width = screen.pixels(f64::from(width)).min(screen.work.width());
        let height = screen.pixels(f64::from(height)).min(screen.work.height());
        // The size asked for is the strip's own; the title bar comes on top.
        let mut frame = RECT { left: 0, top: 0, right: width, bottom: height };
        // SAFETY: fills in the rectangle it is given.
        unsafe {
            AdjustWindowRectExForDpi(
                &mut frame,
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
                0,
                WS_EX_TOOLWINDOW,
                (screen.scale * 96.0).round() as u32,
            );
        }
        let frame = Box4::from(frame);
        let (width, height) = (frame.width(), frame.height().min(screen.work.height()));
        let left = screen.work.left + (screen.work.width() - width).max(0) / 2;
        let top = screen.work.top + (screen.work.height() - height).max(0) / 2;
        set_rect(window, Box4::new(left, top, width, height), HWND_NOTOPMOST);
    }
    // SAFETY: shown without taking the keyboard from the program in use.
    unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
    placed
}

/// The program in front covers this whole screen, as a game or a video does.
fn full_screen_on(screen: &Screen) -> bool {
    // SAFETY: read-only questions about the window in front.
    unsafe {
        let front = GetForegroundWindow();
        if front.is_null() || front == GetShellWindow() || IsWindowVisible(front) == 0 {
            return false;
        }
        let mut owner = 0;
        GetWindowThreadProcessId(front, &mut owner);
        if owner == GetCurrentProcessId() {
            return false;
        }
        // Overlays that let clicks through or never take the keyboard are not
        // what the user is looking at.
        let extra = GetWindowLongPtrW(front, GWL_EXSTYLE) as u32;
        if extra & (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE) != 0 {
            return false;
        }
        let mut class = [0u16; 64];
        let length = GetClassNameW(front, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..length]);
        // The desktop and the taskbar.
        if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
            return false;
        }
        // A maximised window keeps its title bar; a full-screen one has none.
        if GetWindowLongPtrW(front, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION {
            return false;
        }
        window_rect(front).is_some_and(|rect| rect.covers(screen.all))
    }
}

/// Put our styles and visibility back, should the window library have
/// rewritten them with its own.
fn repair(window: HWND, kind: Kind) {
    // SAFETY: the window is ours.
    let (extra, visible) = unsafe {
        (GetWindowLongPtrW(window, GWL_EXSTYLE) as u32, IsWindowVisible(window) != 0)
    };
    let ours = WS_EX_TOOLWINDOW | WS_EX_LAYERED;
    if extra & ours != ours {
        dress(window, kind);
        alpha(window, 255);
    }
    if !visible {
        // SAFETY: as above.
        unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
    }
}

/// Called every second while the strip shows: follow changes to the screens
/// and the taskbar, stay above other windows, and stand aside for full-screen
/// programs. Says whether it is standing aside.
pub fn upkeep(window: &dyn iced::window::Window, place: &Place) -> bool {
    let Some(window) = handle(window) else { return false };
    if UNSEEN.get() || MOVING.load(Ordering::SeqCst) != 0 {
        return false;
    }
    let screens = screens();
    let Some((screen, on)) = chosen(&screens, place) else { return false };
    if !place.docked && !on.fill {
        repair(window, Kind::Floating);
        return false;
    }
    let aside = full_screen_on(screen);
    if aside != STOOD_ASIDE.get() {
        STOOD_ASIDE.set(aside);
        // SAFETY: the window is ours.
        unsafe { ShowWindow(window, if aside { SW_HIDE } else { SW_SHOWNOACTIVATE }) };
    }
    if aside {
        return true;
    }
    let home = if on.fill {
        repair(window, Kind::Fill);
        unreserve();
        screen.all
    } else {
        repair(window, Kind::Docked);
        docked(window, screen, place, place.reserve)
    };
    HOME.set(Some(home));
    // SAFETY: as above.
    let topmost = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST != 0;
    set_rect(window, home, if topmost { std::ptr::null_mut() } else { HWND_TOPMOST });
    alpha(window, 255);
    false
}

/// Before the window is closed: give back the room it holds. A newer window
/// may already hold its own, which is left alone.
pub fn release(window: &dyn iced::window::Window) {
    let Some(window) = handle(window) else { return };
    if RESERVED.with_borrow(|held| held.is_some_and(|(other, _)| other == window as isize)) {
        unreserve();
    }
}

/// The window has gone without `release`.
pub fn forget() {
    unreserve();
    HOME.set(None);
    MOVING.store(0, Ordering::SeqCst);
    SLIDES.fetch_add(1, Ordering::SeqCst);
}

/// The way off `edge`, as a direction.
fn outwards(edge: Edge) -> (i32, i32) {
    match edge {
        Edge::Left => (-1, 0),
        Edge::Right => (1, 0),
        Edge::Top => (0, -1),
        Edge::Bottom => (0, 1),
    }
}

/// Slide a docked strip on from its edge, or off it; a floating window just
/// appears or goes. Where another screen or the taskbar lies beyond the edge,
/// the strip only moves a little and fades. Starting part way through a slide
/// carries on from where the window is. `done` is called when it has finished.
pub fn slide(
    window: &dyn iced::window::Window,
    place: &Place,
    coming: bool,
    done: impl Fn() + Send + 'static,
) {
    let screens = screens();
    let (Some(window), Some((screen, on)), Some(home)) =
        (handle(window), chosen(&screens, place), HOME.get())
    else {
        UNSEEN.set(false);
        return done();
    };
    if !coming {
        // Given back first, so windows move once.
        unreserve();
    }
    let own = screen.all.area();
    let onto_another =
        screens.iter().any(|other| place.edge.leads_to(own, other.all.area()));
    // A taskbar between the strip and the screen's edge counts as in the way.
    let at_edge = along(screen.all, place.edge, 1);
    let flush = match place.edge {
        Edge::Left => home.left <= at_edge.left,
        Edge::Right => home.right >= at_edge.right,
        Edge::Top => home.top <= at_edge.top,
        Edge::Bottom => home.bottom >= at_edge.bottom,
    };
    // A filled screen only fades.
    let fades = on.fill || onto_another || !flush;
    let far = if on.fill {
        0
    } else if fades {
        screen.pixels(NUDGE)
    } else {
        screen.pixels(f64::from(place.thickness))
    }
    .max(1);
    let (dx, dy) = outwards(place.edge);

    // How far off it is now: all the way, if it has not been seen yet.
    let unseen = UNSEEN.replace(false);
    let now = window_rect(window).unwrap_or(home);
    let from = if unseen && coming {
        1.0
    } else {
        let off = (now.left - home.left) * dx + (now.top - home.top) * dy;
        (off as f32 / far as f32).clamp(0.0, 1.0)
    };
    let slide = Slide { from, to: if coming { 0.0 } else { 1.0 }, began: Instant::now() };
    let number = SLIDES.fetch_add(1, Ordering::SeqCst) + 1;
    MOVING.store(number, Ordering::SeqCst);

    let window = window as usize;
    std::thread::spawn(move || {
        let window = window as HWND;
        loop {
            if SLIDES.load(Ordering::SeqCst) != number {
                break;
            }
            let (share, arrived) = slide.at(Instant::now());
            let off = (share * far as f32).round() as i32;
            let to = home.moved(dx * off, dy * off);
            // SAFETY: moving a window from another thread is allowed; a handle
            // that has gone is refused.
            unsafe {
                SetWindowPos(
                    window,
                    std::ptr::null_mut(),
                    to.left,
                    to.top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            alpha(window, if fades { (255.0 * (1.0 - share)) as u8 } else { 255 });
            if arrived {
                let _ = MOVING.compare_exchange(number, 0, Ordering::SeqCst, Ordering::SeqCst);
                break;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        done();
    });
}

/// Where a menu page goes: on the inner side of the strip, level with its
/// button, and inside the usable part of the screen. `end` is how far that
/// button is from the end of the strip: the bottom, or the right.
fn beside(
    strip: Box4,
    area: Box4,
    edge: Edge,
    (width, height): (i32, i32),
    end: i32,
    gap: i32,
) -> Box4 {
    let (x, y, height) = if edge.is_vertical() {
        let before = strip.left - gap - width;
        let after = strip.right + gap;
        let x = match edge {
            Edge::Left if after + width <= area.right => after,
            Edge::Left => before,
            _ if before >= area.left => before,
            _ => after,
        };
        let height = height.min(area.height());
        (x, strip.bottom - end - height, height)
    } else {
        let under = area.bottom - strip.bottom - gap;
        let over = strip.top - area.top - gap;
        let (first, other) = if edge == Edge::Top { (under, over) } else { (over, under) };
        let is_first = first >= height || first >= other;
        let below = (edge == Edge::Top) == is_first;
        let height = height.min(if below { under } else { over }).max(1);
        let y = if below { strip.bottom + gap } else { strip.top - gap - height };
        (strip.right - end - width, y, height)
    };
    let x = x.min(area.right - width).max(area.left);
    let y = y.min(area.bottom - height).max(area.top);
    Box4::new(x, y, width, height)
}

/// Show a menu page's window beside the strip. A docked strip's place is known,
/// as it may still be sliding; a floating one is where `strip` says.
pub fn place_panel(
    window: &dyn iced::window::Window,
    place: &Place,
    strip: Option<[f64; 4]>,
    size: (f64, f64),
    end: f64,
    show: Show,
) {
    let screens = screens();
    let (Some(window), Some((screen, _))) = (handle(window), chosen(&screens, place)) else {
        return;
    };
    let strip = match HOME.get().filter(|_| place.docked) {
        Some(home) => home,
        None => match strip {
            Some([x, y, w, h]) => Box4::new(x as i32, y as i32, w as i32, h as i32),
            None => along(screen.work, place.edge, screen.pixels(f64::from(place.thickness))),
        },
    };
    let size = (screen.pixels(size.0), screen.pixels(size.1));
    let home =
        beside(strip, screen.work, place.edge, size, screen.pixels(end), screen.pixels(BESIDE));

    // SAFETY: reads the window's own style.
    let ready = unsafe { IsWindowVisible(window) } != 0;
    if !ready {
        dress(window, Kind::Page);
        alpha(window, 0);
    }
    let drift = screen.pixels(DRIFT);
    let (dx, dy) = outwards(place.edge);
    let start = home.moved(dx * drift, dy * drift);
    set_rect(window, if show == Show::Arriving { start } else { home }, HWND_TOPMOST);
    // SAFETY: shown without taking the keyboard.
    unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
    match show {
        Show::Hidden => alpha(window, 0),
        Show::Staying => alpha(window, 255),
        // Start a little towards the strip, and settle.
        Show::Arriving => {
            let window = window as usize;
            std::thread::spawn(move || {
                let window = window as HWND;
                let began = Instant::now();
                loop {
                    let t = (began.elapsed().as_secs_f32() / ARRIVE).min(1.0);
                    let left = (1.0 - t).powi(3);
                    let off = (left * drift as f32).round() as i32;
                    // SAFETY: as in `slide`.
                    unsafe {
                        SetWindowPos(
                            window,
                            std::ptr::null_mut(),
                            home.left + dx * off,
                            home.top + dy * off,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                    alpha(window, (255.0 * (1.0 - left)) as u8);
                    if t >= 1.0 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
            });
        }
    }
}

// ----- The colour picker ------------------------------------------------------

thread_local! {
    /// The pick in progress on this thread: where was clicked, and whether it
    /// is over.
    static PICKED: Cell<(Option<(i32, i32)>, bool)> = const { Cell::new((None, false)) };
}

unsafe extern "system" fn picking(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let finish = |at: Option<(i32, i32)>| PICKED.set((at, true));
    // SAFETY: called by Windows for the picker's own window.
    unsafe {
        match message {
            // Held until the button is let go, so nothing below gets the click.
            WM_LBUTTONDOWN => {
                SetCapture(window);
                0
            }
            WM_LBUTTONUP => {
                let mut point = POINT { x: 0, y: 0 };
                GetCursorPos(&mut point);
                ReleaseCapture();
                finish(Some((point.x, point.y)));
                0
            }
            WM_RBUTTONUP => {
                finish(None);
                0
            }
            WM_KEYDOWN if wparam == usize::from(VK_ESCAPE) => {
                finish(None);
                0
            }
            WM_CLOSE => {
                finish(None);
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

/// How often the picker looks for Escape and puts itself back on top.
const PICK_TICK: u32 = 40;
/// A picker nobody uses goes away by itself, rather than sit over the screen.
const PICK_LONGEST: Duration = Duration::from_secs(60);

/// The colour of one point on the screen.
fn pixel((x, y): (i32, i32)) -> Option<Rgb> {
    // SAFETY: the screen's drawing context is released after use.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let colour = GetPixel(screen, x, y);
        ReleaseDC(std::ptr::null_mut(), screen);
        (colour != CLR_INVALID)
            .then(|| Rgb(colour as u8, (colour >> 8) as u8, (colour >> 16) as u8))
    }
}

/// Let the user click anywhere to take that colour. `done` gets it, or `None`
/// after Escape, a right click or a minute of nothing. A sheet almost too faint to see covers the
/// screens so the click goes nowhere else; EdgeMon reads only the one point.
pub fn pick_colour(done: impl FnOnce(Option<Rgb>) + Send + 'static) {
    std::thread::spawn(move || {
        let class: Vec<u16> = "EdgeMonPick\0".encode_utf16().collect();
        // SAFETY: the class and window live on this thread, with its own
        // message loop, and the window is destroyed before returning.
        let at = unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let mut info: WNDCLASSW = std::mem::zeroed();
            info.lpfnWndProc = Some(picking);
            info.hInstance = instance;
            info.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_CROSS);
            info.lpszClassName = class.as_ptr();
            // Fails harmlessly the second time.
            RegisterClassW(&info);
            let sheet = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if sheet.is_null() {
                return done(None);
            }
            SetLayeredWindowAttributes(sheet, 0, 1, LWA_ALPHA);
            PICKED.set((None, false));
            ShowWindow(sheet, SW_SHOW);
            SetForegroundWindow(sheet);
            SetTimer(sheet, 1, PICK_TICK, None);
            let began = Instant::now();
            let mut message: MSG = std::mem::zeroed();
            while !PICKED.get().1 && GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                if message.message == WM_TIMER {
                    // Another program may take the keyboard, or open over the
                    // sheet: Escape still has to work and a click still land.
                    if GetAsyncKeyState(i32::from(VK_ESCAPE)) < 0 || began.elapsed() > PICK_LONGEST {
                        break;
                    }
                    SetWindowPos(
                        sheet,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            ReleaseCapture();
            DestroyWindow(sheet);
            // Wait for the sheet to be gone from the screen before reading it.
            DwmFlush();
            PICKED.get().0
        };
        std::thread::sleep(Duration::from_millis(60));
        done(at.and_then(pixel));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Box4 = Box4 { left: 0, top: 0, right: 1920, bottom: 1032 };

    #[test]
    fn a_strip_lies_along_its_edge() {
        let at = |edge| {
            let b = along(AREA, edge, 96);
            (b.left, b.top, b.width(), b.height())
        };
        assert_eq!(at(Edge::Left), (0, 0, 96, 1032));
        assert_eq!(at(Edge::Right), (1824, 0, 96, 1032));
        assert_eq!(at(Edge::Top), (0, 0, 1920, 96));
        assert_eq!(at(Edge::Bottom), (0, 936, 1920, 96));
    }

    #[test]
    fn the_menu_opens_beside_the_strip_and_on_screen() {
        let menu = |edge, height, end| {
            let strip = along(AREA, edge, 96);
            let b = beside(strip, AREA, edge, (320, height), end, 8);
            (b.left, b.top, b.width(), b.height())
        };
        // Level with its button, counted from the bottom of the strip.
        assert_eq!(menu(Edge::Right, 300, 34), (1496, 698, 320, 300));
        assert_eq!(menu(Edge::Left, 300, 124), (104, 608, 320, 300));
        // A tall one stays on the screen.
        assert_eq!(menu(Edge::Right, 1100, 124), (1496, 0, 320, 1032));
        // Under a top strip and over a bottom one, ending at the button.
        assert_eq!(menu(Edge::Top, 600, 42), (1558, 104, 320, 600));
        assert_eq!(menu(Edge::Bottom, 600, 246), (1354, 328, 320, 600));
    }

    #[test]
    fn covering_the_whole_screen_is_full_screen() {
        let screen = Box4 { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert!(screen.covers(screen));
        assert!(Box4 { left: -8, top: -8, right: 1928, bottom: 1088 }.covers(screen));
        assert!(!AREA.covers(screen));
    }
}
