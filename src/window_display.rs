use objc2::{MainThreadMarker, rc::Weak};
use objc2_app_kit::{NSScreen, NSView, NSWindow};
use objc2_core_foundation::{CFRetained, CFUUID};
use objc2_foundation::{NSNumber, NSPoint, NSRect, NSSize, ns_string};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ptr::NonNull;

const STORAGE_KEY: &str = "window_display";

#[link(name = "ColorSync", kind = "framework")]
unsafe extern "C-unwind" {
    fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> Option<NonNull<CFUUID>>;
}

#[derive(Default)]
pub(crate) struct WindowDisplay(Weak<NSWindow>);

impl WindowDisplay {
    pub(crate) fn restore(cc: &eframe::CreationContext<'_>) -> Self {
        let Some((window, mtm)) = native_window(cc) else {
            return Self::default();
        };
        if let Some(saved) = cc
            .storage
            .and_then(|storage| storage.get_string(STORAGE_KEY))
        {
            let screens = NSScreen::screens(mtm);
            let target = screens
                .iter()
                .find(|screen| display_id(screen).as_deref() == Some(saved.as_str()))
                .or_else(|| screens.firstObject());
            if let Some(target) = target
                && window.screen().as_deref() != Some(&*target)
            {
                // eframe restores the last unzoomed position. Move to the actual last display
                // before the window is shown (and before eframe enters saved fullscreen mode).
                let zoomed = window.isZoomed();
                if zoomed {
                    window.zoom(None);
                }
                window
                    .setFrame_display(fit_on_display(window.frame(), target.visibleFrame()), false);
                if zoomed {
                    window.zoom(None);
                }
            }
        }
        Self(Weak::new(&window))
    }

    pub(crate) fn save(&self, storage: &mut dyn eframe::Storage) {
        if let Some(id) = self
            .0
            .load()
            .and_then(|window| window.screen())
            .and_then(|screen| display_id(&screen))
        {
            storage.set_string(STORAGE_KEY, id);
        }
    }
}

fn native_window(
    cc: &eframe::CreationContext<'_>,
) -> Option<(objc2::rc::Retained<NSWindow>, MainThreadMarker)> {
    let mtm = MainThreadMarker::new()?;
    let handle = cc.window_handle().ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: the creation context lends a live AppKit NSView, and we are on the main thread.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    Some((view.window()?, mtm))
}

fn display_id(screen: &NSScreen) -> Option<String> {
    let number = screen
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))?;
    let id = number.downcast::<NSNumber>().ok()?.unsignedIntValue();
    if id == 0 {
        return None;
    }
    // SAFETY: the number comes from AppKit's display description. A non-null UUID is owned
    // by the caller under Core Foundation's Create Rule.
    let uuid = unsafe { CFRetained::from_raw(CGDisplayCreateUUIDFromDisplayID(id)?) };
    Some(CFUUID::new_string(None, Some(&uuid))?.to_string())
}

fn fit_on_display(frame: NSRect, available: NSRect) -> NSRect {
    let width = frame.size.width.min(available.size.width);
    let height = frame.size.height.min(available.size.height);
    NSRect::new(
        NSPoint::new(
            available.origin.x + (available.size.width - width) / 2.0,
            available.origin.y + (available.size.height - height) / 2.0,
        ),
        NSSize::new(width, height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centers_the_window_on_the_target_display_and_fits_the_work_area() {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1400.0, 1100.0));
        let target = NSRect::new(NSPoint::new(-1920.0, 24.0), NSSize::new(1920.0, 1000.0));
        let placement = fit_on_display(frame, target);
        assert_eq!(placement.origin, NSPoint::new(-1660.0, 24.0));
        assert_eq!(placement.size, NSSize::new(1400.0, 1000.0));
    }
}
