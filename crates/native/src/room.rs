//! Keeping other windows out from under a docked strip. macOS cannot reserve
//! screen space, so this looks for windows reaching under the strip and moves or
//! narrows them, which needs the Accessibility permission. Sizes are in points,
//! counted down from the top of the main screen, as macOS does for windows.

use std::ffi::{c_char, c_void, CStr};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use edgemon_core::Edge;
use objc2_app_kit::NSEvent;

/// How often windows are looked at, only while there is room to keep.
const LOOK_EVERY: Duration = Duration::from_millis(300);
/// Near enough to count as touching, not overlapping.
const SLACK: f64 = 1.0;
/// A window ending this near the screen's edge was sized to it (macOS can leave
/// a margin round tiled windows), so it is narrowed where it stands.
const SIZED_TO_EDGE: f64 = 12.0;
/// Narrower or lower than this looks broken: the window is moved instead.
const SMALLEST: f64 = 200.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The room to keep: a strip along one edge of a screen's usable area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Space {
    pub screen: Rect,
    pub edge: Edge,
    pub thickness: f64,
}

impl Space {
    /// Where a window has to be to clear the strip; `None` if it can stay. A
    /// window mostly on another screen is left alone.
    pub fn cleared(&self, window: Rect) -> Option<Rect> {
        self.clear_of(window, true)
    }

    /// The same without changing its size, for a window that would not narrow;
    /// `None` if it does not fit beside the strip.
    fn shifted(&self, window: Rect) -> Option<Rect> {
        self.clear_of(window, false)
            .filter(|to| (to.width, to.height) == (window.width, window.height))
    }

    fn clear_of(&self, window: Rect, may_narrow: bool) -> Option<Rect> {
        let screen = self.screen;
        let (x, y) = (window.x + window.width / 2.0, window.y + window.height / 2.0);
        if x < screen.x || x > screen.x + screen.width {
            return None;
        }
        if y < screen.y || y > screen.y + screen.height {
            return None;
        }
        let sideways = self.edge.is_vertical();
        let (at, length, from, to) = if sideways {
            (window.x, window.width, screen.x, screen.x + screen.width)
        } else {
            (window.y, window.height, screen.y, screen.y + screen.height)
        };
        // Worked out with the strip at the far end; the near end is its mirror.
        let near = matches!(self.edge, Edge::Left | Edge::Top);
        let flip = |at: f64, length: f64| if near { from + to - at - length } else { at };
        let (at, length) = clear(flip(at, length), length, (from, to), self.thickness, may_narrow)?;
        let at = flip(at, length);
        Some(if sideways {
            Rect { x: at, width: length, ..window }
        } else {
            Rect { y: at, height: length, ..window }
        })
    }
}

/// One direction of `cleared`, with the strip taking the last `strip` points of
/// `from..to`.
fn clear(
    at: f64,
    length: f64,
    (from, to): (f64, f64),
    strip: f64,
    may_narrow: bool,
) -> Option<(f64, f64)> {
    let limit = to - strip;
    if at + length <= limit + SLACK {
        return None;
    }
    let start = at.max(from);
    let sized = may_narrow && (at + length - to).abs() <= SIZED_TO_EDGE;
    if sized && limit - start >= SMALLEST {
        return Some((start, limit - start));
    }
    // Keep its size if it fits beside the strip at all.
    if length <= limit - from {
        return Some((limit - length, length));
    }
    Some((from, limit - from))
}

fn same(a: Rect, b: Rect) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= 2.0;
    near(a.x, b.x) && near(a.y, b.y) && near(a.width, b.width) && near(a.height, b.height)
}

enum Ask {
    Keep(Option<Space>),
    Stop(Sender<()>),
}

/// The thread that does the moving, so a slow app never stalls the strip.
pub struct Room {
    ask: Sender<Ask>,
    asked: Option<Space>,
}

impl Room {
    pub fn new() -> Self {
        let (ask, asked) = channel();
        std::thread::spawn(move || keep(&asked));
        Self { ask, asked: None }
    }

    /// Keep this room clear from now on. `None` puts back what was moved.
    pub fn keep(&mut self, space: Option<Space>) {
        if space != self.asked {
            self.asked = space;
            let _ = self.ask.send(Ask::Keep(space));
        }
    }

    /// Put windows back before the app goes.
    pub fn stop(&mut self) {
        let (done, finished) = channel();
        if self.ask.send(Ask::Stop(done)).is_ok() {
            let _ = finished.recv_timeout(Duration::from_secs(2));
        }
    }
}

fn keep(asked: &Receiver<Ask>) {
    // SAFETY: the system-wide element is ours to release; a timeout set on it
    // applies to every request, so a hung app cannot hold this thread for long.
    unsafe {
        let all = CFType::wrap_under_create_rule(AXUIElementCreateSystemWide());
        AXUIElementSetMessagingTimeout(all.as_CFTypeRef(), 0.25);
    }
    let mut mover = Mover::default();
    let mut space: Option<Space> = None;
    loop {
        let next = match space {
            Some(_) => asked.recv_timeout(LOOK_EVERY),
            // Nothing to keep clear: sleep until there is.
            None => asked.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match next {
            Ok(Ask::Keep(new)) => {
                mover.put_back();
                space = new;
            }
            Ok(Ask::Stop(done)) => {
                mover.put_back();
                let _ = done.send(());
                return;
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(space) = &space {
                    mover.clear(space);
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

struct Moved {
    window: CFType,
    from: Rect,
    to: Rect,
}

#[derive(Default)]
struct Mover {
    moved: Vec<Moved>,
    /// Windows that would not clear the strip: where they stayed, and how
    /// many ways have been tried.
    stuck: Vec<(CFType, Rect, u8)>,
}

impl Mover {
    fn clear(&mut self, space: &Space) {
        // Not while a button is down: the window may still be being dragged.
        if !trusted() || NSEvent::pressedMouseButtons() != 0 {
            return;
        }
        for app in apps_under(space) {
            for window in windows_of(app) {
                let Some(now) = frame_of(&window) else {
                    continue;
                };
                let tried = self
                    .stuck
                    .iter()
                    .find(|(w, at, _)| *w == window && same(*at, now))
                    .map_or(0, |stuck| stuck.2);
                // Narrow or move it; if it will not narrow, move it over; then
                // leave it be until it changes.
                let target = match tried {
                    0 => space.cleared(now),
                    1 => space.shifted(now),
                    _ => None,
                };
                let Some(target) = target else {
                    continue;
                };
                set_frame(&window, now, target);
                let got = frame_of(&window).unwrap_or(target);
                self.stuck.retain(|(w, ..)| *w != window);
                if space.cleared(got).is_some() {
                    self.stuck.push((window.clone(), got, tried + 1));
                }
                // Some apps answer before they have moved.
                let to = if same(got, now) { target } else { got };
                // Moved twice over, it still goes back to where it began.
                let ours = self.moved.iter().find(|m| m.window == window && same(m.to, now));
                let from = ours.map_or(now, |m| m.from);
                self.moved.retain(|m| m.window != window);
                self.moved.push(Moved { window, from, to });
            }
        }
    }

    /// Only windows still where they were put go back.
    fn put_back(&mut self) {
        for Moved { window, from, to } in self.moved.drain(..) {
            if frame_of(&window).is_some_and(|now| same(now, to)) {
                set_frame(&window, to, from);
            }
        }
        self.stuck.clear();
    }
}

/// Whether macOS lets this app move any other app's windows. From macOS 27.3
/// that may be only the apps the user chose; `trusted_for_all` tells.
pub fn trusted() -> bool {
    // SAFETY: takes nothing and only answers.
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Whether macOS lets this app move every other app's windows.
pub fn trusted_for_all() -> bool {
    match every_app() {
        Some(option) => {
            let options = CFDictionary::from_CFType_pairs(&[option]);
            // SAFETY: the dictionary lives through the call.
            unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) != 0 }
        }
        None => trusted(),
    }
}

/// Whether macOS has the newer permission, given under System & App Protection
/// Override (27.3 and later).
pub fn per_app() -> bool {
    every_app().is_some()
}

/// The option naming every app as the target. macOS 27.3 added it, so it is
/// looked up while running: linking to it would stop older macOS starting us.
fn every_app() -> Option<(CFString, CFType)> {
    let constant = |name: &CStr| {
        // SAFETY: a plain lookup by a nul-ended name.
        let found = unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) } as *const CFStringRef;
        // SAFETY: when found, the symbol is a constant holding a CFString.
        (!found.is_null()).then(|| unsafe { CFString::wrap_under_get_rule(*found) })
    };
    let key = constant(c"kAXTrustedCheckOptionTargetBundleIdentifier")?;
    let all = constant(c"kAXTrustedCheckTargetAllApplications")?;
    Some((key, all.as_CFType()))
}

/// Have macOS ask for the permission, if it is not given yet.
pub fn ask() {
    let prompt = CFString::from_static_string("AXTrustedCheckOptionPrompt");
    let mut options = vec![(prompt, CFBoolean::true_value().as_CFType())];
    // Without a target, macOS 27.3 asks nothing.
    options.extend(every_app());
    let options = CFDictionary::from_CFType_pairs(&options);
    // SAFETY: the dictionary lives through the call.
    unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) };
}

fn dictionary(value: CFTypeRef) -> CFDictionary<CFString, CFType> {
    // SAFETY: only called on values macOS documents as dictionaries with text keys.
    unsafe { CFDictionary::wrap_under_get_rule(value as CFDictionaryRef) }
}

fn number(dict: &CFDictionary<CFString, CFType>, key: &'static str) -> Option<f64> {
    dict.find(CFString::from_static_string(key))?.downcast::<CFNumber>()?.to_f64()
}

/// The ordinary windows of other apps on screen: whose, and where. Needs no
/// permission.
fn ordinary_windows() -> Vec<(i32, Rect)> {
    // On screen only, without the desktop.
    // SAFETY: the call takes plain numbers and returns an array we own, or null.
    let list = unsafe { CGWindowListCopyWindowInfo(1 | 16, 0) };
    if list.is_null() {
        return Vec::new();
    }
    // SAFETY: not null, and owned by us from here.
    let list: CFArray = unsafe { CFArray::wrap_under_create_rule(list) };
    let own = f64::from(std::process::id());
    let mut windows = Vec::new();
    for item in list.iter() {
        let window = dictionary(*item);
        let bounds = window.find(CFString::from_static_string("kCGWindowBounds"));
        let (Some(layer), Some(app), Some(bounds)) = (
            number(&window, "kCGWindowLayer"),
            number(&window, "kCGWindowOwnerPID"),
            bounds,
        ) else {
            continue;
        };
        let bounds = dictionary(bounds.as_CFTypeRef());
        let (Some(x), Some(y), Some(width), Some(height)) = (
            number(&bounds, "X"),
            number(&bounds, "Y"),
            number(&bounds, "Width"),
            number(&bounds, "Height"),
        ) else {
            continue;
        };
        let unseen = number(&window, "kCGWindowAlpha") == Some(0.0);
        if layer != 0.0 || app == own || unseen {
            continue;
        }
        windows.push((app as i32, Rect { x, y, width, height }));
    }
    windows
}

/// The apps with a window reaching under the strip.
fn apps_under(space: &Space) -> Vec<i32> {
    let mut apps = Vec::new();
    for (app, window) in ordinary_windows() {
        if space.cleared(window).is_some() && !apps.contains(&app) {
            apps.push(app);
        }
    }
    apps
}

/// Whether two areas share more than a sliver.
fn overlap(a: Rect, b: Rect) -> bool {
    a.x + a.width - SLACK > b.x
        && b.x + b.width - SLACK > a.x
        && a.y + a.height - SLACK > b.y
        && b.y + b.height - SLACK > a.y
}

/// Whether another app's window reaches into `area`.
pub fn covered(area: Rect) -> bool {
    ordinary_windows().iter().any(|(_, window)| overlap(*window, area))
}

fn attribute(element: &CFType, name: &'static str) -> Option<CFType> {
    let name = CFString::from_static_string(name);
    let mut value: CFTypeRef = std::ptr::null();
    // SAFETY: on success `value` is a new reference, which the wrapper releases.
    unsafe {
        let error = AXUIElementCopyAttributeValue(
            element.as_CFTypeRef(),
            name.as_concrete_TypeRef(),
            &mut value,
        );
        (error == 0 && !value.is_null()).then(|| CFType::wrap_under_create_rule(value))
    }
}

fn is(element: &CFType, name: &'static str) -> bool {
    attribute(element, name)
        .and_then(|value| value.downcast::<CFBoolean>())
        .is_some_and(bool::from)
}

/// An app's ordinary windows: not dialogs, minimised or full screen ones.
fn windows_of(app: i32) -> Vec<CFType> {
    // SAFETY: a new element for this process id, released by the wrapper.
    let app = unsafe { CFType::wrap_under_create_rule(AXUIElementCreateApplication(app)) };
    let Some(windows) = attribute(&app, "AXWindows").and_then(|list| list.downcast::<CFArray>())
    else {
        return Vec::new();
    };
    windows
        .iter()
        // SAFETY: the array holds elements, kept alive by the new reference.
        .map(|item| unsafe { CFType::wrap_under_get_rule(*item) })
        .filter(|window| {
            attribute(window, "AXSubrole")
                .and_then(|role| role.downcast::<CFString>())
                .is_some_and(|role| role.to_string() == "AXStandardWindow")
                && !is(window, "AXMinimized")
                && !is(window, "AXFullScreen")
        })
        .collect()
}

/// A point or a size, as the two numbers it is made of.
#[repr(C)]
#[derive(Default)]
struct Pair(f64, f64);

const POINT: u32 = 1;
const SIZE: u32 = 2;

fn pair(element: &CFType, name: &'static str, kind: u32) -> Option<Pair> {
    let value = attribute(element, name)?;
    let mut pair = Pair::default();
    // SAFETY: `Pair` is laid out as the point or size that `kind` names.
    let read = unsafe { AXValueGetValue(value.as_CFTypeRef(), kind, (&raw mut pair).cast()) };
    (read != 0).then_some(pair)
}

fn set_pair(element: &CFType, name: &'static str, kind: u32, pair: Pair) {
    let name = CFString::from_static_string(name);
    // SAFETY: the new value copies the pair and is released by the wrapper.
    unsafe {
        let value = AXValueCreate(kind, (&raw const pair).cast());
        if value.is_null() {
            return;
        }
        let value = CFType::wrap_under_create_rule(value);
        AXUIElementSetAttributeValue(
            element.as_CFTypeRef(),
            name.as_concrete_TypeRef(),
            value.as_CFTypeRef(),
        );
    }
}

fn frame_of(window: &CFType) -> Option<Rect> {
    let Pair(x, y) = pair(window, "AXPosition", POINT)?;
    let Pair(width, height) = pair(window, "AXSize", SIZE)?;
    Some(Rect { x, y, width, height })
}

fn set_frame(window: &CFType, from: Rect, to: Rect) {
    let resize = from.width != to.width || from.height != to.height;
    // Size either side of the move: an app may limit one by where it is.
    if resize {
        set_pair(window, "AXSize", SIZE, Pair(to.width, to.height));
    }
    set_pair(window, "AXPosition", POINT, Pair(to.x, to.y));
    if resize {
        set_pair(window, "AXSize", SIZE, Pair(to.width, to.height));
    }
}

/// Search every library already loaded.
const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *const c_void;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> u8;
    fn AXUIElementCreateSystemWide() -> CFTypeRef;
    fn AXUIElementCreateApplication(process: i32) -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(
        element: CFTypeRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementSetAttributeValue(
        element: CFTypeRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> i32;
    fn AXUIElementSetMessagingTimeout(element: CFTypeRef, seconds: f32) -> i32;
    fn AXValueCreate(kind: u32, value: *const c_void) -> CFTypeRef;
    fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> u8;
    fn CGWindowListCopyWindowInfo(options: u32, relative_to: u32) -> CFArrayRef;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Air's usable screen with a strip 96 wide on each side in turn.
    fn space(edge: Edge) -> Space {
        let screen = Rect { x: 0.0, y: 33.0, width: 1470.0, height: 873.0 };
        Space { screen, edge, thickness: 96.0 }
    }

    fn window(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect { x, y, width, height }
    }

    /// The calls that need no permission, and one that does, asked about this
    /// test itself (which has no windows).
    #[test]
    fn asking_the_system_does_not_crash() {
        let screen = window(0.0, 0.0, 100_000.0, 100_000.0);
        let wide = Space { screen, edge: Edge::Right, thickness: 99_900.0 };
        println!("{} apps reach past the first 100 points", apps_under(&wide).len());
        assert!(windows_of(std::process::id() as i32).is_empty());
        // Both only ask; neither prompts.
        println!("per app: {}, all apps: {}", per_app(), trusted_for_all());
    }

    #[test]
    fn windows_clear_of_the_strip_stay() {
        let space = space(Edge::Right);
        assert_eq!(space.cleared(window(100.0, 100.0, 800.0, 500.0)), None);
        assert_eq!(space.cleared(window(0.0, 33.0, 1374.0, 873.0)), None);
    }

    #[test]
    fn a_window_filling_the_screen_or_half_of_it_is_narrowed_where_it_stands() {
        let space = space(Edge::Right);
        let full = window(0.0, 33.0, 1470.0, 873.0);
        assert_eq!(space.cleared(full), Some(window(0.0, 33.0, 1374.0, 873.0)));
        let right_half = window(735.0, 33.0, 735.0, 873.0);
        assert_eq!(space.cleared(right_half), Some(window(735.0, 33.0, 639.0, 873.0)));
        // With the margin macOS can leave round a tile.
        let tiled = window(739.0, 41.0, 723.0, 857.0);
        assert_eq!(space.cleared(tiled), Some(window(739.0, 41.0, 635.0, 857.0)));
    }

    #[test]
    fn a_window_dragged_under_is_moved_and_keeps_its_size() {
        let space = space(Edge::Right);
        let dragged = window(900.0, 200.0, 500.0, 400.0);
        assert_eq!(space.cleared(dragged), Some(window(874.0, 200.0, 500.0, 400.0)));
        // Too wide to fit beside the strip at all.
        let wide = window(20.0, 200.0, 1420.0, 400.0);
        assert_eq!(space.cleared(wide), Some(window(0.0, 200.0, 1374.0, 400.0)));
    }

    #[test]
    fn works_on_every_edge() {
        let full = window(0.0, 33.0, 1470.0, 873.0);
        assert_eq!(space(Edge::Left).cleared(full), Some(window(96.0, 33.0, 1374.0, 873.0)));
        assert_eq!(space(Edge::Top).cleared(full), Some(window(0.0, 129.0, 1470.0, 777.0)));
        assert_eq!(space(Edge::Bottom).cleared(full), Some(window(0.0, 33.0, 1470.0, 777.0)));
        // What has been cleared stays put.
        for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
            let once = space(edge).cleared(full).unwrap();
            assert_eq!(space(edge).cleared(once), None, "{edge:?}");
        }
    }

    #[test]
    fn a_window_that_will_not_narrow_is_moved_if_it_fits() {
        let space = space(Edge::Right);
        let right_half = window(735.0, 33.0, 735.0, 873.0);
        assert_eq!(space.shifted(right_half), Some(window(639.0, 33.0, 735.0, 873.0)));
        assert_eq!(space.shifted(window(0.0, 33.0, 1470.0, 873.0)), None);
    }

    #[test]
    fn a_window_on_another_screen_is_left_alone() {
        let space = space(Edge::Right);
        assert_eq!(space.cleared(window(1400.0, 100.0, 800.0, 500.0)), None);
        assert_eq!(space.cleared(window(1600.0, 100.0, 800.0, 500.0)), None);
    }
}
