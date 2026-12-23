//! Notices when the update Sparkle shows is no longer the newest one.
//!
//! Sparkle refuses every check while its update window is open, and Install
//! in that window installs the build found when the window opened. While the
//! window shows, the app reads the feed itself: on first sight and then every
//! few minutes. A newer build closes the stale window, so the next probe
//! offers the newest version instead of one install per release.
use std::time::Duration;

const FEED_INTERVAL: Duration = Duration::from_mins(5);

#[derive(Default)]
pub(super) struct StaleOffer {
    /// The build Sparkle last found, which its window offers.
    shown: Option<u64>,
    /// Sparkle downloaded `shown`: closing its window would keep that
    /// download for later checks, so it is left alone.
    downloaded: bool,
    /// The update window was open at the last poll.
    open: bool,
    next: Duration,
    fetching: bool,
}

impl StaleOffer {
    pub fn found(&mut self, build: &str) {
        self.shown = build.trim().parse().ok();
        self.downloaded = false;
    }
    pub fn downloaded(&mut self) {
        self.downloaded = true;
    }
    /// Whether to read the feed now: only while the update window shows.
    pub fn due(&mut self, now: Duration, window_open: bool) -> bool {
        let opened = window_open && !self.open;
        self.open = window_open;
        if !window_open || self.fetching || self.downloaded || self.shown.is_none() {
            return false;
        }
        if !opened && now < self.next {
            return false;
        }
        self.next = now.saturating_add(FEED_INTERVAL);
        self.fetching = true;
        true
    }
    /// A feed read ended. True when the window offers an older build than
    /// the feed has.
    pub fn fetched(&mut self, latest: Option<u64>) -> bool {
        self.fetching = false;
        !self.downloaded
            && matches!((self.shown, latest), (Some(shown), Some(latest)) if latest > shown)
    }
}

/// The highest `<sparkle:version>` build number in an appcast.
pub(super) fn latest_build(feed: &str) -> Option<u64> {
    feed.split("<sparkle:version>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</sparkle:version>")?.0.trim().parse().ok())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn reads_the_feed_on_first_sight_then_every_five_minutes_while_open() {
        let mut s = StaleOffer::default();
        s.found("212");
        assert!(!s.due(at(0), false));
        assert!(s.due(at(1), true));
        assert!(!s.due(at(2), true), "one read at a time");
        assert!(!s.fetched(Some(212)));
        assert!(!s.due(at(60), true));
        assert!(s.due(at(301), true));
        assert!(
            !s.fetched(None),
            "an unreadable feed never closes the window"
        );
        assert!(!s.due(at(302), false));
        assert!(s.due(at(303), true), "a reopened window reads at once");
    }

    #[test]
    fn a_newer_feed_build_marks_the_open_offer_stale() {
        let mut s = StaleOffer::default();
        s.found("212");
        assert!(s.due(at(0), true));
        assert!(s.fetched(Some(213)));
    }

    #[test]
    fn a_downloaded_offer_is_never_closed() {
        let mut s = StaleOffer::default();
        s.found("212");
        assert!(s.due(at(0), true));
        s.downloaded();
        assert!(!s.fetched(Some(213)));
        assert!(!s.due(at(600), true));
        s.found("213");
        assert!(s.due(at(601), true));
    }

    #[test]
    fn nothing_found_means_nothing_to_compare() {
        let mut s = StaleOffer::default();
        assert!(!s.due(at(0), true));
        s.found("not a build");
        assert!(!s.due(at(1), true));
    }

    #[test]
    fn latest_build_takes_the_highest_version_element() {
        let feed = "<item><sparkle:version>212</sparkle:version></item>\
                    <item><sparkle:version> 213 </sparkle:version>\
                    <sparkle:shortVersionString>0.230.0</sparkle:shortVersionString></item>";
        assert_eq!(latest_build(feed), Some(213));
        assert_eq!(latest_build("<rss></rss>"), None);
        assert_eq!(latest_build("<sparkle:version>x</sparkle:version>"), None);
    }
}
