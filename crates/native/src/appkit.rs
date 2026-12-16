//! The parts of macOS that winit does not cover: putting the window on a screen
//! edge, keeping it on every desktop, and staying out of the Dock.

use std::cell::Cell;
use std::ptr::NonNull;

use block2::RcBlock;
use edgemon_core::config::Area;
use edgemon_core::screen;
use edgemon_core::theme::Rgb;
use edgemon_core::Edge;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSApplication,
    NSApplicationActivationPolicy, NSColor, NSColorSampler, NSColorSpace, NSEvent, NSScreen,
    NSStatusWindowLevel, NSView, NSWindow, NSWindowAnimationBehavior, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_core_graphics::CGDisplayScreenSize;
use objc2_foundation::{ns_string, NSNumber, NSPoint, NSRect, NSSize};
use objc2_quartz_core::{kCACornerCurveContinuous, CAMediaTimingFunction};
use raw_window_handle::RawWindowHandle;

use crate::cards::WINDOW_RADIUS;
use crate::desktop::{Place, Placed, Seen, Show};
use crate::room::Rect;

/// The usable part of a screen, which `room` keeps windows out of.
pub type Usable = Rect;

/// No Dock icon and no menu bar of its own, like other menu-bar style tools.
pub fn hide_from_dock() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm)
            .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}

/// Screen names, numbered where two screens are called the same.
fn names(screens: &[objc2::rc::Retained<NSScreen>]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for screen in screens {
        let plain = screen.localizedName().to_string();
        let mut name = plain.clone();
        let mut number = 2;
        while names.contains(&name) {
            name = format!("{plain} ({number})");
            number += 1;
        }
        names.push(name);
    }
    names
}

/// The part of a screen not covered by the menu bar or the Dock. macOS counts
/// from the bottom left, so "top" is the larger y.
fn frame(area: NSRect, place: &Place) -> NSRect {
    let (x, y) = (area.origin.x, area.origin.y);
    let (width, height) = (area.size.width, area.size.height);
    let thickness = f64::from(place.thickness);
    let (x, y, width, height) = if !place.docked {
        let w = f64::from(place.floating.0).min(width);
        let h = f64::from(place.floating.1).min(height);
        (x + (width - w) / 2.0, y + (height - h) / 2.0, w, h)
    } else {
        match place.edge {
            Edge::Left => (x, y, thickness, height),
            Edge::Right => (x + width - thickness, y, thickness, height),
            Edge::Top => (x, y + height - thickness, width, thickness),
            Edge::Bottom => (x, y, width, thickness),
        }
    };
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

/// The AppKit window behind an iced one. Main thread only.
fn ns_window(window: &dyn iced::window::Window) -> Option<Retained<NSWindow>> {
    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else {
        return None;
    };
    // SAFETY: winit hands out its own NSView, alive as long as the window is,
    // and callers are on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    view.window()
}

/// For a monitor that reports no size, macOS makes one up at 72 dots per inch:
/// a whole number of pixels, which a real size in millimetres all but never is.
fn invented(millimetres: f64) -> bool {
    let pixels = millimetres * 72.0 / 25.4;
    (pixels - pixels.round()).abs() < 0.005
}

/// The size of a screen's glass in millimetres, if it says.
fn millimetres(screen: &NSScreen) -> Option<(u32, u32)> {
    let number = screen.deviceDescription().objectForKey(ns_string!("NSScreenNumber"))?;
    let id = number.downcast_ref::<NSNumber>()?.unsignedIntValue();
    let size = CGDisplayScreenSize(id);
    let real = !(invented(size.width) && invented(size.height));
    (size.width > 0.0 && size.height > 0.0 && real)
        .then(|| (size.width.round() as u32, size.height.round() as u32))
}

/// What is known about each screen there is.
fn describe(screens: &[Retained<NSScreen>]) -> Vec<screen::Screen> {
    screens
        .iter()
        .zip(names(screens))
        .enumerate()
        .map(|(at, (one, name))| {
            let (size, scale) = (one.frame().size, one.backingScaleFactor());
            let pixels = |points: f64| (points * scale).round() as u32;
            screen::Screen {
                name,
                pixels: (pixels(size.width), pixels(size.height)),
                millimetres: millimetres(one),
                primary: at == 0,
            }
        })
        .collect()
}

/// The screens there are now, and the one the window is over.
pub fn look(window: &dyn iced::window::Window) -> Seen {
    let Some(mtm) = MainThreadMarker::new() else { return Seen::default() };
    let screens = NSScreen::screens(mtm).to_vec();
    let known = describe(&screens);
    let under = ns_window(window)
        .and_then(|window| window.screen())
        .and_then(|one| screens.iter().position(|other| other.frame() == one.frame()))
        .map(|at| known[at].name.clone());
    Seen { screens: known, under, held: NSEvent::pressedMouseButtons() != 0 }
}

/// The screen to go on, else the main one, and whether to fill it. The main one
/// is the screen with the menu bar, whichever is in use.
fn chosen(mtm: MainThreadMarker, place: &Place) -> Option<(Retained<NSScreen>, screen::Placement)> {
    let screens = NSScreen::screens(mtm).to_vec();
    let known = describe(&screens);
    let here = known.first().map(|one| one.name.as_str());
    let on = screen::place(&known, place.screen.as_deref(), here, &place.fill);
    let at = known.iter().position(|one| Some(&one.name) == on.screen.as_ref())?;
    Some((screens[at].clone(), on))
}

/// Round the corners as the system rounds its own windows. A window with a
/// title bar already has them; ours without one does not.
fn round(window: &NSWindow) {
    let Some(view) = window.contentView() else { return };
    view.setWantsLayer(true);
    let Some(layer) = view.layer() else { return };
    layer.setCornerRadius(f64::from(WINDOW_RADIUS));
    // The curve Apple's own windows use, not a plain quarter circle.
    // SAFETY: a constant string that the system provides.
    layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
    layer.setMasksToBounds(true);
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.invalidateShadow();
}

/// Where the window is, as `[x, y, width, height]`.
pub fn frame_of(window: &dyn iced::window::Window) -> Option<[f64; 4]> {
    let frame = ns_window(window)?.frame();
    Some([frame.origin.x, frame.origin.y, frame.size.width, frame.size.height])
}

/// Space between the strip and the menu.
const BESIDE: f64 = 8.0;
/// How far the menu moves as it arrives, and how long it takes.
const DRIFT: f64 = 14.0;
const ARRIVE: f64 = 0.18;

/// Where a menu page goes: on the inner side of the strip, level with its
/// button, and inside the usable part of the screen. `end` is how far that
/// button is from the end of the strip: the bottom, or the right.
fn beside(
    strip: NSRect,
    area: NSRect,
    edge: Edge,
    (width, height): (f64, f64),
    end: f64,
) -> NSRect {
    let (left, bottom) = (area.origin.x, area.origin.y);
    let (right, top) = (left + area.size.width, bottom + area.size.height);
    let (x, y, height) = if edge.is_vertical() {
        let before = strip.origin.x - BESIDE - width;
        let after = strip.origin.x + strip.size.width + BESIDE;
        let x = match edge {
            Edge::Left if after + width <= right => after,
            Edge::Left => before,
            _ if before >= left => before,
            _ => after,
        };
        (x, strip.origin.y + end, height.min(area.size.height))
    } else {
        let under = strip.origin.y - BESIDE - bottom;
        let over = top - (strip.origin.y + strip.size.height) - BESIDE;
        let (first, other) = if edge == Edge::Top { (under, over) } else { (over, under) };
        let is_first = first >= height || first >= other;
        let below = (edge == Edge::Top) == is_first;
        let height = height.min(if below { under } else { over });
        let y = if below {
            strip.origin.y - BESIDE - height
        } else {
            strip.origin.y + strip.size.height + BESIDE
        };
        (strip.origin.x + strip.size.width - end - width, y, height)
    };
    let x = x.min(right - width).max(left);
    let y = y.min(top - height).max(bottom);
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

/// Show a menu page's window beside the strip. A docked strip's place is worked
/// out, as it may still be sliding; a floating one is where `strip` says.
pub fn place_panel(
    window: &dyn iced::window::Window,
    place: &Place,
    strip: Option<[f64; 4]>,
    size: (f64, f64),
    end: f64,
    show: Show,
) {
    let found = MainThreadMarker::new()
        .and_then(|mtm| Some((ns_window(window)?, chosen(mtm, place)?.0.visibleFrame())));
    let Some((ns_window, area)) = found else { return };
    let strip = match strip.filter(|_| !place.docked) {
        Some([x, y, w, h]) => NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)),
        None => frame(area, place),
    };
    let home = beside(strip, area, place.edge, size, end);

    ns_window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    ns_window.setMovable(false);
    ns_window.setAnimationBehavior(NSWindowAnimationBehavior::None);
    ns_window.setColorSpace(Some(&NSColorSpace::deviceRGBColorSpace()));
    round(&ns_window);
    ns_window.setHasShadow(true);
    if show != Show::Arriving {
        ns_window.setFrame_display(home, true);
        ns_window.setAlphaValue(if show == Show::Hidden { 0.0 } else { 1.0 });
        ns_window.orderFrontRegardless();
        return;
    }

    // Start a little towards the strip, and settle.
    let (dx, dy) = match place.edge {
        Edge::Left => (-DRIFT, 0.0),
        Edge::Right => (DRIFT, 0.0),
        Edge::Top => (0.0, DRIFT),
        Edge::Bottom => (0.0, -DRIFT),
    };
    let start = NSRect::new(NSPoint::new(home.origin.x + dx, home.origin.y + dy), home.size);
    ns_window.setFrame_display(start, true);
    ns_window.setAlphaValue(0.0);
    ns_window.orderFrontRegardless();
    let changes = RcBlock::new(move |context: NonNull<NSAnimationContext>| {
        // SAFETY: AppKit passes the context that is current for this block.
        let context = unsafe { context.as_ref() };
        context.setDuration(ARRIVE);
        let timing = CAMediaTimingFunction::functionWithControlPoints(0.16, 1.0, 0.3, 1.0);
        context.setTimingFunction(Some(&timing));
        let animated = ns_window.animator();
        animated.setFrame_display(home, true);
        animated.setAlphaValue(1.0);
    });
    NSAnimationContext::runAnimationGroup(&changes);
}

/// Move the window into place. Answers with the screens there are, the one it
/// went on, and that one's usable part, counted as for `Rect`. An `unseen`
/// window is left see-through, to be brought on by `slide`.
pub fn place(window: &dyn iced::window::Window, place: &Place, unseen: bool) -> Placed {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("edgemon: the window can only be placed from the main thread");
        return Placed::default();
    };
    let screens = NSScreen::screens(mtm).to_vec();
    let mut placed = Placed { screens: describe(&screens), ..Placed::default() };

    let Some(ns_window) = ns_window(window) else {
        return placed;
    };
    let Some((screen, on)) = chosen(mtm, place) else {
        return placed;
    };
    placed.on = on;
    let usable = screen.visibleFrame();
    // Windows are counted down from the top of the first screen.
    let main_height = screens.first().map_or(0.0, |first| first.frame().size.height);
    let usable = Rect {
        x: usable.origin.x,
        y: main_height - (usable.origin.y + usable.size.height),
        width: usable.size.width,
        height: usable.size.height,
    };

    if placed.on.fill {
        ns_window.setStyleMask(NSWindowStyleMask::Borderless);
    }
    if place.docked || placed.on.fill {
        ns_window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        ns_window.setMovable(false);
        ns_window.setHasShadow(false);
        // macOS has its own shrink and fade for closing windows; `slide` is enough.
        ns_window.setAnimationBehavior(NSWindowAnimationBehavior::None);
        // A whole screen has square corners of its own.
        if !placed.on.fill {
            round(&ns_window);
        }
    }
    let mut rect = frame(screen.visibleFrame(), place);
    if placed.on.fill {
        // All of it, over the menu bar and the Dock.
        rect = screen.frame();
        ns_window.setLevel(NSStatusWindowLevel);
    } else if !place.docked {
        // The size asked for is the strip's own; the title bar comes on top.
        rect = ns_window.frameRectForContentRect(rect);
    }
    ns_window.setColorSpace(Some(&NSColorSpace::deviceRGBColorSpace()));
    ns_window.setFrame_display(rect, true);
    ns_window.setAlphaValue(if unseen { 0.0 } else { 1.0 });
    ns_window.orderFrontRegardless();
    placed.usable = Some(usable);
    placed
}

/// Seconds to come on, and to leave: leaving is quicker.
const COME: f64 = 0.24;
const LEAVE: f64 = 0.17;
/// How far the strip moves when it cannot slide right off the screen.
const NUDGE: f64 = 28.0;

/// An AppKit rectangle with y downwards, for comparing screens.
fn area(rect: NSRect) -> Area {
    let top = -(rect.origin.y + rect.size.height);
    [rect.origin.x, top, rect.size.width, rect.size.height].map(|n| n as f32)
}

/// Slide a docked strip on from its edge, or off it; a floating window fades.
/// If another screen lies beyond that edge, the strip would slide onto it, so
/// it only moves a little and fades. Starting part way through a slide carries
/// on from where the window is. `done` is called when it has finished.
pub fn slide(
    window: &dyn iced::window::Window,
    place: &Place,
    coming: bool,
    done: impl Fn() + 'static,
) {
    let found = MainThreadMarker::new().and_then(|mtm| {
        Some((ns_window(window)?, chosen(mtm, place)?, NSScreen::screens(mtm).to_vec()))
    });
    let Some((ns_window, (screen, on), screens)) = found else {
        return done();
    };
    // A filled screen only fades, as a floating window does.
    let docked = place.docked && !on.fill;

    let own = area(screen.frame());
    let onto_another = screens
        .iter()
        .any(|other| place.edge.leads_to(own, area(other.frame())));
    let fades = !docked || onto_another;
    let far = if !docked {
        0.0
    } else if onto_another {
        NUDGE
    } else {
        f64::from(place.thickness)
    };
    let there = ns_window.frame();
    let home = if docked { frame(screen.visibleFrame(), place) } else { there };
    let (dx, dy) = match place.edge {
        Edge::Left => (-far, 0.0),
        Edge::Right => (far, 0.0),
        Edge::Top => (0.0, far),
        Edge::Bottom => (0.0, -far),
    };
    let away = NSRect::new(NSPoint::new(home.origin.x + dx, home.origin.y + dy), home.size);

    // A window not yet seen starts from off the edge.
    if coming && ns_window.alphaValue() == 0.0 {
        ns_window.setFrame_display(away, false);
        ns_window.setAlphaValue(if fades { 0.0 } else { 1.0 });
    }
    let target = if coming { home } else { away };
    let alpha = if coming || !fades { 1.0 } else { 0.0 };
    // Quick to start and soft to land coming on; the reverse going.
    let (time, curve) = if coming {
        (COME, [0.16, 1.0, 0.3, 1.0])
    } else {
        (LEAVE, [0.5, 0.0, 0.85, 0.4])
    };

    let changes = RcBlock::new(move |context: NonNull<NSAnimationContext>| {
        // SAFETY: AppKit passes the context that is current for this block.
        let context = unsafe { context.as_ref() };
        context.setDuration(time);
        let [a, b, c, d] = curve;
        let timing = CAMediaTimingFunction::functionWithControlPoints(a, b, c, d);
        context.setTimingFunction(Some(&timing));
        let animated = ns_window.animator();
        animated.setFrame_display(target, true);
        animated.setAlphaValue(alpha);
    });
    let finished = RcBlock::new(done);
    NSAnimationContext::runAnimationGroup_completionHandler(&changes, Some(&finished));
}

/// Show the system's colour loupe. `done` gets the colour clicked, or `None`
/// if it was dismissed. The system samples the screen itself, so EdgeMon needs
/// no screen recording permission. Call on the main thread.
pub fn pick_colour(done: impl FnOnce(Option<Rgb>) + 'static) {
    let Some(mtm) = MainThreadMarker::new() else {
        return done(None);
    };
    // The window draws in the screen's own colour space, so ask for the
    // picked colour's numbers in that space: the two then match exactly.
    let space = NSScreen::mainScreen(mtm)
        .and_then(|screen| screen.colorSpace())
        .unwrap_or_else(NSColorSpace::sRGBColorSpace);
    let done = Cell::new(Some(done));
    let handler = RcBlock::new(move |color: *mut NSColor| {
        let Some(done) = done.take() else { return };
        // SAFETY: AppKit passes a colour that lives for this call, or nothing.
        let color = unsafe { color.as_ref() };
        done(color.and_then(|c| c.colorUsingColorSpace(&space)).map(|c| {
            Rgb::from_shares(c.redComponent(), c.greenComponent(), c.blueComponent())
        }));
    });
    // The sampler keeps itself alive until it has an answer.
    let sampler = NSColorSampler::new();
    // SAFETY: the handler has the signature the method expects.
    unsafe { sampler.showSamplerWithSelectionHandler(&handler) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(edge: Edge, docked: bool) -> (f64, f64, f64, f64) {
        // A 1470 x 956 screen with the Dock below and the menu bar above.
        let area = NSRect::new(NSPoint::new(0.0, 60.0), NSSize::new(1470.0, 864.0));
        let place = Place {
            edge,
            thickness: 96,
            docked,
            screen: None,
            floating: (96, 400),
            reserve: false,
            fill: Default::default(),
        };
        let r = frame(area, &place);
        (r.origin.x, r.origin.y, r.size.width, r.size.height)
    }

    #[test]
    fn docks_inside_the_menu_bar_and_dock() {
        assert_eq!(placed(Edge::Left, true), (0.0, 60.0, 96.0, 864.0));
        assert_eq!(placed(Edge::Right, true), (1374.0, 60.0, 96.0, 864.0));
        assert_eq!(placed(Edge::Top, true), (0.0, 828.0, 1470.0, 96.0));
        assert_eq!(placed(Edge::Bottom, true), (0.0, 60.0, 1470.0, 96.0));
        assert_eq!(placed(Edge::Right, false), (687.0, 292.0, 96.0, 400.0));
    }

    #[test]
    fn a_made_up_screen_size_is_told_from_a_real_one() {
        assert!(invented(2560.0 * 25.4 / 72.0) && invented(720.0 * 25.4 / 72.0));
        assert!([355.0, 100.0, 217.0, 54.0, 291.0, 189.0].iter().all(|&mm| !invented(mm)));
    }

    #[test]
    fn the_menu_opens_beside_the_strip_and_on_screen() {
        let area = NSRect::new(NSPoint::new(0.0, 60.0), NSSize::new(1470.0, 864.0));
        let menu = |edge, docked, height, end| {
            let place = Place {
                edge,
                thickness: 96,
                docked,
                screen: None,
                floating: (96, 400),
                reserve: false,
                fill: Default::default(),
            };
            let r = beside(frame(area, &place), area, edge, (320.0, height), end);
            (r.origin.x, r.origin.y, r.size.width, r.size.height)
        };
        // Level with its button, a short page sits where the button is.
        assert_eq!(menu(Edge::Right, true, 300.0, 34.0), (1046.0, 94.0, 320.0, 300.0));
        assert_eq!(menu(Edge::Left, true, 300.0, 124.0), (104.0, 184.0, 320.0, 300.0));
        // A tall one stays on the screen.
        assert_eq!(menu(Edge::Right, true, 850.0, 124.0), (1046.0, 74.0, 320.0, 850.0));
        // Under a top strip and over a bottom one, ending at the button.
        assert_eq!(menu(Edge::Top, true, 600.0, 42.0), (1108.0, 220.0, 320.0, 600.0));
        assert_eq!(menu(Edge::Bottom, true, 600.0, 246.0), (904.0, 164.0, 320.0, 600.0));
        assert_eq!(menu(Edge::Right, false, 600.0, 34.0), (359.0, 324.0, 320.0, 600.0));
    }
}
