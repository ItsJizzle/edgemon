//! The parts of macOS that winit does not cover: putting the window on a screen
//! edge, keeping it on every desktop, and staying out of the Dock.

use std::cell::Cell;

use block2::RcBlock;
use edgemon_core::theme::Rgb;
use edgemon_core::Edge;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSColor, NSColorSampler, NSColorSpace, NSScreen, NSView, NSWindowCollectionBehavior,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::RawWindowHandle;

/// Where the window goes.
#[derive(Debug, Clone)]
pub struct Place {
    pub edge: Edge,
    pub thickness: u32,
    pub docked: bool,
    /// Screen name. `None` is the screen in use.
    pub screen: Option<String>,
    /// Size when floating.
    pub floating: (u32, u32),
}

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

/// Move the window into place. Returns the names of the screens there are.
pub fn place(window: &dyn iced::window::Window, place: &Place) -> Vec<String> {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("edgemon: the window can only be placed from the main thread");
        return Vec::new();
    };
    let screens = NSScreen::screens(mtm).to_vec();
    let names = names(&screens);

    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else {
        return names;
    };
    // SAFETY: winit hands out its own NSView, alive as long as the window is,
    // and this runs on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let Some(ns_window) = view.window() else {
        return names;
    };

    let chosen = place
        .screen
        .as_ref()
        .and_then(|wanted| names.iter().position(|name| name == wanted))
        .map(|at| screens[at].clone())
        .or_else(|| NSScreen::mainScreen(mtm));
    let Some(screen) = chosen else {
        return names;
    };

    if place.docked {
        ns_window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        ns_window.setMovable(false);
        ns_window.setHasShadow(false);
    }
    let mut rect = frame(screen.visibleFrame(), place);
    if !place.docked {
        // The size asked for is the strip's own; the title bar comes on top.
        rect = ns_window.frameRectForContentRect(rect);
    }
    ns_window.setColorSpace(Some(&NSColorSpace::deviceRGBColorSpace()));
    ns_window.setFrame_display(rect, true);
    ns_window.orderFrontRegardless();
    names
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
        let place = Place { edge, thickness: 96, docked, screen: None, floating: (96, 400) };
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
}
