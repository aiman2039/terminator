//! Closes Sparkle's update window when the feed has a newer build
//! (`crate::stale_offer`), so Install never lands on an outdated release.
use super::*;
use objc2_foundation::{NSData, NSURL};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// The latest feed build from the reader thread, taken by the next poll.
pub(super) type FeedResult = Arc<Mutex<Option<Option<u64>>>>;

pub(super) fn watch(delegate: &UpdateDelegate, feed_url: Option<&str>, now: Duration) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let ivars = delegate.ivars();
    let alert = update_alert(mtm);
    let finished = ivars.feed.lock().ok().and_then(|mut slot| slot.take());
    if let Some(latest) = finished
        && ivars.stale.borrow_mut().fetched(latest)
        && let Some(alert) = &alert
    {
        dismiss(alert);
        // Probe at once: the closed window ends Sparkle's session, and the
        // newer build has not been offered in this launch.
        ivars.schedule.borrow_mut().reset();
        return;
    }
    let Some(url) = feed_url else {
        return;
    };
    if !ivars.stale.borrow_mut().due(now, alert.is_some()) {
        return;
    }
    let slot = Arc::clone(&ivars.feed);
    let url = url.to_owned();
    std::thread::spawn(move || {
        let latest = read_latest_build(&url);
        if let Ok(mut slot) = slot.lock() {
            *slot = Some(latest);
        }
        if let Some(ctx) = CONTEXT.get() {
            ctx.request_repaint();
        }
    });
}

/// Sparkle's visible "update available" window controller, if any.
fn update_alert(mtm: MainThreadMarker) -> Option<Retained<objc2_app_kit::NSWindowController>> {
    let class = AnyClass::get(c"SUUpdateAlert")?;
    NSApplication::sharedApplication(mtm)
        .windows()
        .iter()
        .filter(|window| window.isVisible())
        .find_map(|window| {
            window
                .windowController()
                .filter(|controller| controller.isKindOfClass(class))
        })
}

/// The window's own Remind Me Later: Sparkle gets a Dismiss reply and ends
/// the session, keeping nothing of an update it never downloaded.
fn dismiss(alert: &objc2_app_kit::NSWindowController) {
    if alert.respondsToSelector(sel!(remindMeLater:)) {
        // SAFETY: `alert` is Sparkle's SUUpdateAlert, which implements the
        // `remindMeLater:` action taking a nullable sender.
        unsafe {
            let _: () = msg_send![alert, remindMeLater: Option::<&AnyObject>::None];
        }
    }
}

/// Reads the appcast on this (background) thread.
fn read_latest_build(url: &str) -> Option<u64> {
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::URLWithString(&NSString::from_str(url))?;
        let data = NSData::dataWithContentsOfURL(&url)?;
        crate::stale_offer::latest_build(&String::from_utf8_lossy(&data.to_vec()))
    })
}
