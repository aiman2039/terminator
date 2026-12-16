//! Browser host for builds without the `webview` feature. Panes show an error
//! and the rest of the app is unchanged.
use crate::browser::{BrowserTarget, nav::NavState};
use eframe::egui;
use std::{collections::HashMap, collections::HashSet, path::Path};

const UNAVAILABLE: &str = "Embedded browser is not included in this build. Use Open in browser.";

pub(crate) struct VisibleBrowser {
    pub key: String,
    pub target: BrowserTarget,
    pub rect: egui::Rect,
    #[expect(
        dead_code,
        reason = "set by the pane view; only the webview host reads it"
    )]
    pub zoom: f32,
    pub viewport: egui::ViewportId,
}

pub(crate) struct SyncInput<'a> {
    pub ctx: &'a egui::Context,
    pub frame: &'a eframe::Frame,
    pub visible: &'a [VisibleBrowser],
    pub covers: &'a [(egui::ViewportId, egui::Rect)],
    pub data_dir: &'a Path,
}

pub(crate) struct BrowserHost {
    errors: HashMap<String, String>,
}

impl BrowserHost {
    pub fn new() -> Self {
        Self {
            errors: HashMap::new(),
        }
    }

    pub fn error(&self, key: &str) -> Option<&str> {
        self.errors.get(key).map(String::as_str)
    }

    pub fn drop_view(&mut self, key: &str) {
        self.errors.remove(key);
    }

    pub fn retain(&mut self, keys: &HashSet<String>) {
        self.errors.retain(|key, _| keys.contains(key));
    }

    pub fn zoom(&self, _key: &str) -> f64 {
        1.0
    }

    pub fn set_zoom(&mut self, _key: &str, _level: f64) {}

    pub fn run_script(&self, _key: &str, _script: &str) {}

    pub fn start_pick(&self, _key: &str, _token: &str) -> bool {
        false
    }

    pub fn cancel_pick(&self, _key: &str, _token: &str) {}

    pub fn poll_pick(&self, _key: &str, _token: &str) {}

    pub fn take_pick(&self, _key: &str) -> Option<String> {
        None
    }

    pub fn set_devtools(&mut self, _enabled: bool) {}

    pub fn open_devtools(&self, _key: &str) {}

    pub fn nav(&self, _key: &str) -> NavState {
        NavState::default()
    }

    pub fn stop(&self, _key: &str) {}

    pub fn navigate(&mut self, _key: &str, _target: &BrowserTarget) -> bool {
        false
    }

    pub fn committed(&mut self, _key: &str, _target: BrowserTarget) {}

    pub fn take_navigations(&mut self) -> Vec<(String, BrowserTarget)> {
        Vec::new()
    }

    pub fn go_back(&self, _key: &str) {}

    pub fn go_forward(&self, _key: &str) {}

    pub fn reload_view(&self, _key: &str) -> bool {
        false
    }

    pub fn take_opens(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    pub fn hide_all(&mut self) {}

    pub fn dismiss_download(&self, _key: &str) {}

    pub fn shutdown(&mut self) {
        self.errors.clear();
    }

    pub fn retain_windows(&mut self, _open: impl Fn(egui::ViewportId) -> bool) {}

    pub fn sync(&mut self, input: SyncInput<'_>) {
        for pane in input.visible {
            self.errors.insert(pane.key.clone(), UNAVAILABLE.into());
        }
    }
}
