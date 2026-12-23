//! The apps running on a Mac, as the Dock lists them, and bringing one forward.
//! Neither needs any permission.

use std::collections::HashMap;
use std::sync::Arc;

use edgemon_core::media::Art;
use edgemon_core::sensors::RunningApp;
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext,
    NSImage, NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

/// Icons are kept at this many pixels a side.
const PIXELS: usize = 96;

#[derive(Default)]
pub struct Running {
    icons: HashMap<u32, Option<Art>>,
    /// The app last in front that was not us: pressing the strip does not move it.
    front: Option<u32>,
}

impl Running {
    /// The apps that show in the Dock, oldest first.
    pub fn list(&mut self) -> Vec<RunningApp> {
        let own = std::process::id() as i32;
        let apps: Vec<_> = NSWorkspace::sharedWorkspace()
            .runningApplications()
            .to_vec()
            .into_iter()
            .filter(|app| {
                app.activationPolicy() == NSApplicationActivationPolicy::Regular
                    && app.processIdentifier() > 0
                    && app.processIdentifier() != own
            })
            .collect();
        if let Some(app) = apps.iter().find(|app| app.isActive()) {
            self.front = Some(app.processIdentifier() as u32);
        }
        self.icons.retain(|pid, _| apps.iter().any(|a| a.processIdentifier() as u32 == *pid));
        apps.iter()
            .map(|app| {
                let pid = app.processIdentifier() as u32;
                let icon = self
                    .icons
                    .entry(pid)
                    .or_insert_with(|| app.icon().and_then(|image| picture(pid, &image)))
                    .clone();
                RunningApp {
                    pid,
                    name: app.localizedName().map(|n| n.to_string()).unwrap_or_default(),
                    active: self.front == Some(pid),
                    icon,
                }
            })
            .collect()
    }
}

/// Draw an icon into plain pixels.
fn picture(pid: u32, image: &NSImage) -> Option<Art> {
    // SAFETY: with no planes given, AppKit makes and owns a buffer of the shape
    // described: 8 bits, red green blue alpha.
    let bitmap: Retained<NSBitmapImageRep> = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            PIXELS as isize,
            PIXELS as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            (PIXELS * 4) as isize,
            32,
        )
    }?;
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    let side = PIXELS as f64;
    image.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(side, side)));
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();
    let data = bitmap.bitmapData();
    if data.is_null() {
        return None;
    }
    // SAFETY: the buffer is PIXELS rows of PIXELS * 4 bytes, alive with `bitmap`.
    let mut pixels = unsafe { std::slice::from_raw_parts(data, PIXELS * PIXELS * 4) }.to_vec();
    // AppKit holds colours already dimmed by their transparency; undo that.
    for p in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(p[3]);
        if alpha > 0 && alpha < 255 {
            for c in &mut p[..3] {
                *c = (u32::from(*c) * 255 / alpha).min(255) as u8;
            }
        }
    }
    Some(Art {
        // Apart from cover art's numbers, and new for a new app.
        id: 1 << 63 | u64::from(pid),
        width: PIXELS as u32,
        height: PIXELS as u32,
        pixels: Arc::new(pixels),
    })
}

/// Bring an app forward, as pressing it in the Dock would: its windows come up
/// on whichever screen they are on, and a closed or minimised one reopens.
pub fn activate(pid: u32) {
    let Some(app) =
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid as i32)
    else {
        return;
    };
    let Some(url) = app.bundleURL() else { return };
    let how = NSWorkspaceOpenConfiguration::configuration();
    NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(
        &url, &how, None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_the_apps_draws_their_icons() {
        let apps = Running::default().list();
        let drawn = apps
            .iter()
            .filter_map(|a| a.icon.as_ref())
            .filter(|i| i.pixels.chunks_exact(4).any(|p| p[3] > 0))
            .count();
        println!("{} apps, {drawn} with icons", apps.len());
    }
}
