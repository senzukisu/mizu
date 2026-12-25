//! State needed synchronously inside engine callbacks (navigation and request decisions).
//!
//! It lives apart from [`crate::app::App`] so decisions never wait for, or re-enter, the main
//! browser state. Borrows are always short and never span a call into the engine.

use mizu_core::ids::{TabId, WindowId};
use mizu_engine::{View, ViewKey};
use mizu_privacy::{BlockStats, ContentBlocker};
use mizu_userscripts::ScriptStore;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Tab { window: WindowId, tab: TabId },
    Chrome(WindowId),
    Flyout(WindowId),
}

pub struct Hot {
    pub roles: HashMap<ViewKey, Role>,
    pub views: HashMap<ViewKey, View>,
    pub private: HashSet<ViewKey>,
    /// Top-level URL each tab is showing or loading; the "source" for blocking decisions.
    pub top_urls: HashMap<ViewKey, String>,
    /// Tabs the browser itself is navigating to an internal page.
    pub internal_allowed: HashSet<ViewKey>,

    pub blocker: Option<Arc<ContentBlocker>>,
    pub content_blocking: bool,
    /// Hosts where Mizu Shield is switched off by the user.
    pub allowlist: HashSet<String>,
    pub global_privacy_control: bool,
    /// HTTPS-First: on, the sites allowed over HTTP (settings plus this session), and the
    /// `http://` address each view is currently trying over HTTPS.
    pub https_first: bool,
    pub http_allowed: HashSet<String>,
    pub https_pending: HashMap<ViewKey, String>,
    /// Fingerprinting defence: on, the sites excepted, and a random key per site for this
    /// session (never stored).
    pub fingerprinting: bool,
    /// Strict level: also a generic graphics card, common screen size, fixed hardware.
    pub fp_strict: bool,
    pub fp_exceptions: HashSet<String>,
    /// Per tab: the scripts on the current page that read fingerprintable APIs, and which.
    pub fp_report: HashMap<ViewKey, crate::scripts::FpReport>,
    /// Secret for this run of Mizu; with the top site's name it gives the site's key.
    pub fp_secret: u32,
    /// Theme attributes for internal pages' `<html>` element (see `theme::html_attrs`).
    pub theme_attrs: String,
    /// Hosts the user chose to open despite a document-level block (this session only).
    pub document_exceptions: HashSet<String>,
    /// Requests blocked on the current page of each tab.
    pub page_blocked: HashMap<ViewKey, PageBlocked>,
    /// Remove tracking parameters from links; per tab, the address that was cleaned last (a
    /// site that insists on its parameter gets it the second time, not an endless loop).
    pub strip_tracking: bool,
    pub stripped: HashMap<ViewKey, String>,
    /// Per tab: token of the running element picker.
    pub pick_tokens: HashMap<ViewKey, String>,
    pub stats: BlockStats,
    pub stats_dirty: bool,

    pub scripts: ScriptStore,
    /// Per tab: tokens and script ids of the last two userscript injections, newest first.
    pub gm_tokens: HashMap<ViewKey, Vec<(String, Vec<String>)>>,
    /// Per tab: the id of the newest top-level navigation.
    pub nav_ids: HashMap<ViewKey, u64>,
    /// When the current top-level navigation of each tab started (load-time logging).
    pub nav_started: HashMap<ViewKey, std::time::Instant>,
    /// Per tab: token of the login-capture script on the current page.
    pub pw_tokens: HashMap<ViewKey, String>,
    /// Media hub: per-document token of the media script, and remembered site volumes.
    pub media_tokens: HashMap<ViewKey, String>,
    /// Generic element hiding: the page's token and its `#@#` exceptions.
    pub cosmetic_pages: HashMap<ViewKey, (String, std::collections::HashSet<String>)>,
    pub site_volumes: HashMap<String, u32>,
    pub media_hub: bool,
    /// "Open in media player" target, and whether the interface is in Russian.
    pub media_player: Option<crate::players::Player>,
    /// Page context menus are drawn by Mizu.
    pub mizu_page_menu: bool,
    pub ui_ru: bool,
    /// Offer to save passwords (Mizu Passwords enabled).
    pub password_capture: bool,
    /// Picture-in-picture button on videos.
    pub pip_button: bool,
    /// Keyboard shortcuts in effect (defaults plus the user's changes).
    pub bindings: crate::shortcuts::Bindings,
    /// Views recording a new shortcut in Settings: every key goes to the page.
    pub capturing_keys: std::collections::HashSet<ViewKey>,
    /// JSON configuration for the picture-in-picture script.
    pub pip_config: String,
    /// Experimental changes to web pages.
    pub page_tweaks: crate::scripts::PageTweaks,
}

thread_local! {
    static HOT: RefCell<Option<Hot>> = const { RefCell::new(None) };
}

pub fn install(hot: Hot) {
    HOT.with(|h| *h.borrow_mut() = Some(hot));
}

/// Runs `f` with the hot state. Returns `None` before initialisation (or on re-entrancy, which
/// the design prevents but we never want to panic on).
pub fn with<R>(f: impl FnOnce(&mut Hot) -> R) -> Option<R> {
    HOT.with(|h| {
        let mut guard = h.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

pub fn view(key: ViewKey) -> Option<View> {
    with(|h| h.views.get(&key).cloned()).flatten()
}

pub fn role(key: ViewKey) -> Option<Role> {
    with(|h| h.roles.get(&key).copied()).flatten()
}

pub fn register(key: ViewKey, role: Role, private: bool) {
    with(|h| {
        h.roles.insert(key, role);
        if private {
            h.private.insert(key);
        }
    });
}

/// What Shield stopped on one page.
#[derive(Debug, Clone, Default)]
pub struct PageBlocked {
    pub total: u32,
    pub hosts: HashMap<String, u32>,
}

impl PageBlocked {
    pub fn add(&mut self, url: &str) {
        self.total += 1;
        let Some(host) = mizu_core::omnibox::host_of(url) else { return };
        // A page can invent host names without end; the counter goes on, the list does not.
        if self.hosts.len() < 200 || self.hosts.contains_key(&host) {
            *self.hosts.entry(host).or_default() += 1;
        }
    }

    /// The list for the Shield panel, most blocked first.
    pub fn to_json(&self) -> serde_json::Value {
        let mut v: Vec<(&String, &u32)> = self.hosts.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
        v.into_iter()
            .take(60)
            .map(|(h, n)| serde_json::json!({ "host": h, "count": n, "kind": mizu_privacy::category::category(h) }))
            .collect()
    }
}

pub fn attach_view(key: ViewKey, view: View) {
    with(|h| {
        h.views.insert(key, view);
    });
}

pub fn forget(key: ViewKey) {
    with(|h| {
        h.roles.remove(&key);
        h.views.remove(&key);
        h.private.remove(&key);
        h.top_urls.remove(&key);
        h.internal_allowed.remove(&key);
        h.page_blocked.remove(&key);
        h.fp_report.remove(&key);
        h.gm_tokens.remove(&key);
        h.nav_ids.remove(&key);
        h.stripped.remove(&key);
        h.pick_tokens.remove(&key);
        h.pw_tokens.remove(&key);
        h.cosmetic_pages.remove(&key);
        h.https_pending.remove(&key);
    });
}

/// Lets the browser navigate `key` to an internal page once.
pub fn allow_internal(key: ViewKey) {
    with(|h| {
        h.internal_allowed.insert(key);
    });
}
