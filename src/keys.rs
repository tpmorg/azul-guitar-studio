//! The space bar and Esc, for the app on a Mac. A plugin leaves it to the DAW.
//!
//! The window only looks at the keyboard when it draws, up to 17 ms after a key
//! goes down, and never twice the same. That is enough to make a loop limp. So
//! this listens to the system directly, which also says when each key was hit.

use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::Arc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSPanel};
use objc2_foundation::NSProcessInfo;

use crate::AzulParams;

const SPACE: u16 = 49;
const ESCAPE: u16 = 53;

thread_local! {
    static LISTENING: Cell<bool> = const { Cell::new(false) };
    static CLICKED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// When the event happened, not when it got here.
fn time_of(event: &NSEvent) -> Instant {
    let ago = NSProcessInfo::processInfo().systemUptime() - event.timestamp();
    let now = Instant::now();
    now.checked_sub(Duration::from_secs_f64(ago.clamp(0.0, 1.0))).unwrap_or(now)
}

/// Starts listening, once. Call it from the window's thread.
pub fn listen(params: &Arc<AzulParams>) {
    let Some(main) = MainThreadMarker::new() else { return };
    if LISTENING.replace(true) {
        return;
    }
    let params = params.clone();
    let down = Cell::new(false);
    let block = RcBlock::new(move |event: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
        let pass = event.as_ptr();
        // SAFETY: the system hands over a live event for the length of this call.
        let event = unsafe { event.as_ref() };
        let kind = event.r#type();
        if kind == NSEventType::LeftMouseDown {
            CLICKED.set(Some(time_of(event)));
            return pass;
        }
        let key = event.keyCode();
        if key != SPACE && key != ESCAPE {
            return pass;
        }
        if kind == NSEventType::KeyUp {
            if key == ESCAPE || !down.replace(false) {
                return pass;
            }
            params.looper.release(time_of(event));
            return null_mut();
        }
        let chord = NSEventModifierFlags::Command | NSEventModifierFlags::Control | NSEventModifierFlags::Option;
        // In a file dialog, space is for typing a name and Esc closes it.
        let typing = event.window(main).is_none_or(|w| w.downcast_ref::<NSPanel>().is_some() || w.attachedSheet().is_some());
        if event.modifierFlags().intersects(chord) || typing {
            return pass;
        }
        // A key that is kept down repeats.
        if event.isARepeat() {
            return null_mut();
        }
        if key == ESCAPE {
            params.looper.stop(time_of(event));
        } else {
            down.set(true);
            params.looper.press(time_of(event));
        }
        null_mut()
    });
    let wanted = NSEventMask::KeyDown | NSEventMask::KeyUp | NSEventMask::LeftMouseDown;
    // SAFETY: the block returns the event it was given, or null.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(wanted, &block) };
    // It listens for as long as the app is open.
    std::mem::forget(monitor);
}

/// When the mouse button last went down, if that was just now.
pub fn clicked() -> Option<Instant> {
    CLICKED.get().filter(|t| t.elapsed() < Duration::from_millis(250))
}
