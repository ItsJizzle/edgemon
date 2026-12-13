//! Turns a GTK window into a docked wlr-layer-shell surface.

use std::ffi::{c_char, c_int, c_void};

use edgemon_core::{Config, Edge};
use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;

// From gtk-layer-shell.h
const LAYER_TOP: c_int = 2;
const EDGE_LEFT: c_int = 0;
const EDGE_RIGHT: c_int = 1;
const EDGE_TOP: c_int = 2;
const EDGE_BOTTOM: c_int = 3;
const KEYBOARD_NONE: c_int = 0;

extern "C" {
    fn gtk_layer_is_supported() -> c_int;
    fn gtk_layer_init_for_window(window: *mut c_void);
    fn gtk_layer_set_namespace(window: *mut c_void, name: *const c_char);
    fn gtk_layer_set_layer(window: *mut c_void, layer: c_int);
    fn gtk_layer_set_anchor(window: *mut c_void, edge: c_int, anchored: c_int);
    fn gtk_layer_set_exclusive_zone(window: *mut c_void, zone: c_int);
    fn gtk_layer_set_keyboard_mode(window: *mut c_void, mode: c_int);
    fn gtk_layer_set_monitor(window: *mut c_void, monitor: *mut c_void);
}

/// Monitors are identified by their position in GDK's list.
pub fn screens() -> Vec<String> {
    let count = gtk::gdk::Display::default().map_or(0, |display| display.n_monitors());
    (0..count).map(|index| index.to_string()).collect()
}

/// Call on the main thread, before the window is first shown. Returns false if
/// the desktop has no layer-shell (GNOME, for one).
pub fn dock(window: &gtk::ApplicationWindow, config: &Config) -> bool {
    // SAFETY: plain C calls on the main thread with a live GtkWindow pointer.
    if unsafe { gtk_layer_is_supported() } == 0 {
        return false;
    }
    if window.is_mapped() {
        window.hide();
    }
    let window_ptr: *mut gtk::ffi::GtkWindow = window.upcast_ref::<gtk::Window>().to_glib_none().0;
    let ptr = window_ptr.cast::<c_void>();
    let thickness = config.thickness as c_int;
    let vertical = config.edge.is_vertical();

    let anchors = match config.edge {
        Edge::Left => [EDGE_LEFT, EDGE_TOP, EDGE_BOTTOM],
        Edge::Right => [EDGE_RIGHT, EDGE_TOP, EDGE_BOTTOM],
        Edge::Top => [EDGE_TOP, EDGE_LEFT, EDGE_RIGHT],
        Edge::Bottom => [EDGE_BOTTOM, EDGE_LEFT, EDGE_RIGHT],
    };

    // SAFETY: as above.
    unsafe {
        gtk_layer_init_for_window(ptr);
        gtk_layer_set_namespace(ptr, c"edgemon".as_ptr());
        gtk_layer_set_layer(ptr, LAYER_TOP);
        for edge in anchors {
            gtk_layer_set_anchor(ptr, edge, 1);
        }
        gtk_layer_set_exclusive_zone(ptr, if config.reserve { thickness } else { 0 });
        gtk_layer_set_keyboard_mode(ptr, KEYBOARD_NONE);
    }

    let monitor = config
        .monitor
        .as_ref()
        .and_then(|name| name.parse::<i32>().ok())
        .and_then(|index| gtk::gdk::Display::default()?.monitor(index));
    if let Some(monitor) = monitor {
        let monitor_ptr: *mut gtk::gdk::ffi::GdkMonitor = monitor.to_glib_none().0;
        // SAFETY: as above, and `monitor` is alive for the call.
        unsafe { gtk_layer_set_monitor(ptr, monitor_ptr.cast()) };
    }

    // The layer surface takes its thickness from GTK; the other side stretches.
    window.set_size_request(
        if vertical { thickness } else { -1 },
        if vertical { -1 } else { thickness },
    );
    window.resize(
        if vertical { thickness } else { 1 },
        if vertical { 1 } else { thickness },
    );
    true
}
