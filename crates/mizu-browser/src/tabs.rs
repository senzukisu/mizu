//! Tab lifecycle, tab events, pop-ups, permissions, downloads and shortcuts.

use crate::app::{App, PendingPermission};
use crate::hot::{self, Role};
use crate::queue;
use crate::shortcuts::Shortcut;
use crate::window::TabState;
use base64::Engine as _;
use mizu_core::ids::{PromptId, TabId, WindowId};
use mizu_core::internal::{InternalPage, is_internal_url};
use mizu_engine::{Download, NewWindowRequest, PermissionRequest, ProfileKind, View, ViewConfig, ViewEvent, ViewKey};
use mizu_privacy::{PermissionDefault, PermissionKind};
use mizu_settings::{NewTabPosition, Settings, TrackingPrevention};
use mizu_storage::PermissionState;
use mizu_tabs::Tab;
use mizu_ui::Event;
use mizu_ui::protocol::FlyoutKind;
use serde_json::json;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub struct OpenOptions {
    pub activate: bool,
    /// The tab receives a `window.open` request: its view must not be navigated by us.
    pub popup: bool,
    /// Create the engine view now even if the tab stays in the background.
    pub load_now: bool,
    /// Insert next to the active tab rather than at the end.
    pub adjacent: bool,
    /// Opened from this tab (a link): with tree tabs it goes under it.
    pub parent: Option<TabId>,
}

impl OpenOptions {
    pub fn foreground() -> Self {
        Self { activate: true, popup: false, load_now: true, adjacent: false, parent: None }
    }
    pub fn background() -> Self {
        Self { activate: false, popup: false, load_now: true, adjacent: true, parent: None }
    }
}

/// Per-view engine settings (cheap; applied to every tab).
pub fn apply_view_settings(settings: &Settings, view: &View) {
    view.apply_live_settings(settings.advanced.developer_tools, settings.security.smartscreen);
}

/// Profile-wide engine settings. These affect every view of the profile, so they are applied
/// once per profile (and again only when settings change). Applying them for each new tab
/// made the engine revisit all open tabs and caused stutter when opening tabs.
pub fn apply_profile_settings(settings: &Settings, view: &View, private: bool) {
    let level = match settings.privacy.tracking_prevention {
        TrackingPrevention::Off => mizu_engine::TrackingLevel::None,
        TrackingPrevention::Basic => mizu_engine::TrackingLevel::Basic,
        TrackingPrevention::Balanced => mizu_engine::TrackingLevel::Balanced,
        TrackingPrevention::Strict => mizu_engine::TrackingLevel::Strict,
    };
    view.set_tracking_prevention(level);
    view.set_autofill(
        settings.privacy.engine_password_saving && !private,
        settings.privacy.engine_autofill && !private,
    );
    view.set_color_scheme(match settings.appearance.theme {
        mizu_settings::Theme::Dark => Some(true),
        mizu_settings::Theme::Light => Some(false),
        mizu_settings::Theme::System => None,
    });
}

impl crate::window::TabState {
    /// Darkens the page when its site is on the list.
    pub fn follow_dark(&mut self, sites: &[String]) {
        let Some(view) = &self.view else { return };
        let on = !sites.is_empty() && sites.contains(&zoom_host(&view.source()));
        if on != self.auto_dark {
            self.auto_dark = on;
            view.set_auto_dark(on);
        }
    }
}

impl App {
    /// Sites to darken now: none in the light theme.
    fn dark_sites(&self) -> Vec<String> {
        if crate::theme::is_dark(&self.settings) { self.settings.appearance.dark_sites.clone() } else { Vec::new() }
    }

    pub fn refresh_dark_sites(&mut self) {
        let sites = self.dark_sites();
        for t in self.windows.iter_mut().flat_map(|w| w.tabs.values_mut()) {
            t.follow_dark(&sites);
        }
    }

    pub fn set_dark_site(&mut self, host: &str, on: bool) {
        let list = &mut self.settings.appearance.dark_sites;
        list.retain(|h| h != host);
        if on {
            list.push(host.to_owned());
            list.sort();
        }
        self.persist_settings();
        self.refresh_dark_sites();
    }
}

/// Background tabs unused for this long get a low memory target (efficiency mode).
const LOW_MEMORY_AFTER: Duration = Duration::from_secs(120);

fn png_data_url(png: &[u8]) -> Option<String> {
    (!png.is_empty()).then(|| format!("data:image/png;base64,{}", base64::prelude::BASE64_STANDARD.encode(png)))
}

impl App {
    // ───────────────────────────── Opening & closing ─────────────────────────────

    pub fn open_tab(&mut self, window: WindowId, url: String, opts: OpenOptions) -> Option<TabId> {
        let position = self.settings.tabs.new_tab_position;
        let tree = self.settings.tabs.tree_tabs;
        let settings = self.settings.clone();
        let w = self.window_mut(window)?;
        // Use the pre-created spare view if there is one: no engine start-up delay.
        let spare = if opts.activate || opts.load_now { w.spare.take() } else { None };
        let tab = match &spare {
            Some(v) => Tab::with_id(TabId(v.key()), url.clone()),
            None => Tab::new(url.clone()),
        };
        let id = tab.id;
        if let Some(parent) = opts.parent.filter(|_| tree && position == NewTabPosition::AfterCurrent) {
            w.strip.insert_child(parent, tab);
        } else if opts.adjacent && position == NewTabPosition::AfterCurrent {
            w.strip.insert_after_active(tab);
        } else {
            w.strip.push(tab);
        }
        w.tabs.insert(id, TabState::new(Some(url.clone())));
        hot::register(id.0, Role::Tab { window, tab: id }, w.private);
        w.state_dirty = true;
        if let Some(view) = spare {
            hot::attach_view(id.0, view.clone());
            if let Some(state) = w.tabs.get_mut(&id) {
                state.view = Some(view.clone());
                state.pending_url = None;
            }
            apply_view_settings(&settings, &view);
            if !opts.popup {
                load(id.0, &view, &url);
            }
            self.schedule_spare();
        }
        if opts.activate {
            self.activate_tab(window, id);
        } else if opts.load_now {
            self.ensure_view(window, id);
        }
        self.session_dirty = true;
        Some(id)
    }

    pub fn activate_tab(&mut self, window: WindowId, tab: TabId) {
        let Some(w) = self.window_mut(window) else { return };
        let previous = w.strip.active();
        if !w.strip.activate(tab) {
            return;
        }
        if let Some(g) = w.strip.get(tab).and_then(|t| t.group) {
            if let Some(group) = w.strip.group_mut(g).filter(|x| x.collapsed) {
                group.collapsed = false;
                w.state_dirty = true;
            }
        }
        // Moving between the two halves of a split keeps both on screen.
        let in_split = |t: TabId| w.split.is_some_and(|s| s.left == t || s.right == t);
        let both_split = previous.is_some_and(in_split) && in_split(tab);
        if let Some(prev) = previous.filter(|p| *p != tab) {
            if let Some(v) = w.tabs.get(&prev).and_then(|t| t.view.clone()) {
                v.find_stop();
                if !both_split {
                    v.set_visible(false);
                }
            }
        }
        let content = w.tab_rect(tab);
        if let Some(state) = w.tabs.get_mut(&tab) {
            state.last_active = Instant::now();
            if let Some(v) = &state.view {
                if state.sleeping {
                    v.resume();
                    state.sleeping = false;
                }
                if state.low_memory {
                    v.set_low_memory(false);
                    state.low_memory = false;
                }
                v.set_bounds(content);
                v.set_visible(true);
                v.focus();
            }
        }
        w.flyout.hide();
        w.sync_split();
        w.state_dirty = true;
        let needs_view = w.tabs.get(&tab).is_some_and(|t| t.view.is_none());
        // A split restored from the last session: its other half loads lazily too.
        let partner = w.split.filter(|_| w.split_visible()).and_then(|s| {
            let other = if s.left == tab { s.right } else if s.right == tab { s.left } else { return None };
            w.tabs.get(&other).is_some_and(|t| t.view.is_none()).then_some(other)
        });
        let title = w.strip.get(tab).map(|t| t.title.clone()).unwrap_or_default();
        let hwnd = w.hwnd;
        crate::window::set_title(hwnd, &if title.is_empty() { "Mizu".to_owned() } else { format!("{title} – Mizu") });
        if needs_view {
            self.ensure_view(window, tab);
        }
        if let Some(other) = partner {
            self.ensure_view(window, other);
        }
        self.session_dirty = true;
    }

    /// Pre-creates a hidden view for the window's next new tab.
    pub fn ensure_spare(&mut self, window: WindowId) {
        let (hwnd, private) = {
            let Some(w) = self.window_mut(window) else { return };
            if w.spare.is_some() || w.spare_creating || !w.chrome_ready {
                return;
            }
            w.spare_creating = true;
            (w.hwnd, w.private)
        };
        let key = TabId::next().0;
        let config = ViewConfig {
            key,
            profile: if private { ProfileKind::Private } else { ProfileKind::Normal },
            chrome: false,
            devtools: self.settings.advanced.developer_tools,
            smartscreen: self.settings.security.smartscreen,
            background: crate::theme::page_rgba(&self.settings, private),
            intercept_all: true,
            internal_scheme: mizu_core::internal::SCHEME.into(),
        };
        let zoom = f64::from(self.settings.appearance.zoom_percent) / 100.0;
        View::create(&self.engine, hwnd, config, self.handler.clone(), move |res| {
            queue::with_app(move |app| {
                let Some(w) = app.window_mut(window) else {
                    if let Ok(v) = res {
                        v.close();
                    }
                    return;
                };
                w.spare_creating = false;
                match res {
                    Ok(v) => {
                        app.apply_session_cookies(&v, private);
                        let Some(w) = app.window_mut(window) else { return };
                        v.set_visible(false);
                        v.set_zoom(zoom);
                        v.set_base_script(hot::with(|h| crate::scripts::fingerprint_base_script(h)).flatten(), || {});
                        w.spare = Some(v);
                    }
                    Err(e) => tracing::warn!(error = %e, "could not create spare view"),
                }
            });
        });
    }

    /// Creates the engine view for a tab if it does not exist yet (lazy loading).
    pub fn ensure_view(&mut self, window: WindowId, tab: TabId) {
        let (hwnd, private) = {
            let Some(w) = self.window_mut(window) else { return };
            let Some(state) = w.tabs.get_mut(&tab) else { return };
            if state.view.is_some() || state.creating {
                return;
            }
            state.creating = true;
            (w.hwnd, w.private)
        };
        let settings_bg = crate::theme::page_rgba(&self.settings, private);
        let config = ViewConfig {
            key: tab.0,
            profile: if private { ProfileKind::Private } else { ProfileKind::Normal },
            chrome: false,
            devtools: self.settings.advanced.developer_tools,
            smartscreen: self.settings.security.smartscreen,
            background: settings_bg,
            intercept_all: true,
            internal_scheme: mizu_core::internal::SCHEME.into(),
        };
        View::create(&self.engine, hwnd, config, self.handler.clone(), move |res| {
            queue::with_app(move |app| app.on_tab_view_created(window, tab, res));
        });
    }

    fn on_tab_view_created(&mut self, window: WindowId, tab: TabId, res: mizu_engine::Result<View>) {
        let view = match res {
            Ok(v) => v,
            Err(e) => {
                tracing::error!(error = %e, "could not create tab view");
                if let Some(t) = self.window_mut(window).and_then(|w| w.tabs.get_mut(&tab)) {
                    t.creating = false;
                    t.crashed = true;
                }
                return;
            }
        };
        // Cookies kept from the last session go in before this view loads anything.
        if let Some(private) = self.window(window).map(|w| w.private) {
            self.apply_session_cookies(&view, private);
        }
        let settings = self.settings.clone();
        let applied = self.profile_settings_applied;
        let clear_flag = self.paths.root.join("clear-on-start");
        let Some(w) = self.window_mut(window) else {
            view.close();
            return;
        };
        // The other half of a split on screen is shown too, not only the active tab.
        let in_split = w.split_visible() && w.split.is_some_and(|s| s.left == tab || s.right == tab);
        let active = w.strip.active() == Some(tab);
        let content = w.tab_rect(tab);
        let Some(state) = w.tabs.get_mut(&tab) else {
            view.close();
            return;
        };
        hot::attach_view(tab.0, view.clone());
        apply_view_settings(&settings, &view);
        // The engine does not always report zoom it was given, so the tab keeps track itself.
        state.zoom = f64::from(settings.appearance.zoom_percent) / 100.0;
        view.set_zoom(state.zoom);
        let profile_slot = usize::from(w.private);
        let apply_profile = !applied[profile_slot];
        if apply_profile {
            apply_profile_settings(&settings, &view, w.private);
        }
        if !w.private && clear_flag.exists() {
            let _ = std::fs::remove_file(&clear_flag);
            let c = settings.privacy.clear_on_exit;
            view.clear_browsing_data(
                mizu_engine::BrowsingDataKinds { cookies: c.cookies, cache: c.cache, site_storage: c.site_storage, ..Default::default() },
                None,
                |_| tracing::info!("cleared browsing data on startup (clear on exit)"),
            );
        }
        state.creating = false;
        state.view = Some(view.clone());
        if active {
            view.set_bounds(content);
            view.set_visible(true);
            view.focus();
        } else if in_split {
            view.set_bounds(content);
            view.set_visible(true);
        } else {
            view.set_visible(false);
        }
        let base = hot::with(|h| crate::scripts::fingerprint_base_script(h)).flatten();
        if let Some(req) = state.pending_new_window.take() {
            state.pending_url = None;
            view.set_base_script(base, || {});
            req.complete_with(&view);
        } else if let Some(url) = state.pending_url.take() {
            let v = view.clone();
            let key = tab.0;
            view.set_base_script(base, move || load(key, &v, &url));
        } else {
            view.set_base_script(base, || {});
        }
        w.state_dirty = true;
        if apply_profile {
            self.profile_settings_applied[profile_slot] = true;
        }
    }

    /// "Unload tab": the page is closed to free memory, the tab stays and reloads its address
    /// when it is opened again (like a tab restored from the last session). Never the active tab.
    pub fn discard_tab(&mut self, window: WindowId, tab: TabId) {
        let Some(w) = self.window_mut(window) else { return };
        if w.strip.active() == Some(tab) {
            return;
        }
        let url = w.strip.get(tab).map(|t| t.url.clone()).unwrap_or_default();
        let Some(state) = w.tabs.get_mut(&tab) else { return };
        let Some(view) = state.view.take() else { return };
        state.pending_url = (!url.is_empty()).then_some(url);
        state.loading = false;
        state.audible = false;
        state.sleeping = false;
        state.low_memory = false;
        w.state_dirty = true;
        view.set_visible(false);
        hot::with(|h| {
            h.views.remove(&tab.0);
            h.top_urls.remove(&tab.0);
            h.page_blocked.remove(&tab.0);
            h.fp_report.remove(&tab.0);
            h.gm_tokens.remove(&tab.0);
            h.nav_ids.remove(&tab.0);
            h.pw_tokens.remove(&tab.0);
        });
        self.retire_view(view);
    }

    /// The default zoom changed: tabs still at the old default (not zoomed by hand) and the
    /// pre-created spare views follow it.
    pub fn apply_default_zoom(&mut self, old: f64) {
        let new = f64::from(self.settings.appearance.zoom_percent) / 100.0;
        for w in &mut self.windows {
            for state in w.tabs.values_mut() {
                if let Some(v) = &state.view {
                    if (state.zoom - old).abs() < 0.005 {
                        v.set_zoom(new);
                        state.zoom = new;
                    }
                }
            }
            if let Some(v) = &w.spare {
                v.set_zoom(new);
            }
            w.state_dirty = true;
        }
    }

    pub fn close_tab(&mut self, window: WindowId, tab: TabId) {
        let Some(w) = self.window_mut(window) else { return };
        // Closing either half ends the split; the other half becomes a normal tab.
        if w.split.is_some_and(|s| s.left == tab || s.right == tab) {
            w.split = None;
        }
        let Some(state) = w.tabs.remove(&tab) else { return };
        if let Some(v) = state.view {
            // Closing a controller blocks for a moment: hide it now and close it after the
            // tab-close animation has finished.
            v.set_visible(false);
            self.retire_view(v);
        }
        let Some(w) = self.window_mut(window) else { return };
        hot::forget(tab.0);
        let next = w.strip.close(tab);
        w.state_dirty = true;
        let empty = w.strip.is_empty();
        self.prompts.retain(|_, p| p.tab != tab);
        if empty {
            self.close_window(window);
            return;
        }
        if let Some(next) = next {
            self.activate_tab(window, next);
        } else if self.window(window).is_some_and(|w| w.strip.active().is_none()) {
            // The space's last tab closed while other spaces still have tabs.
            self.open_tab(window, InternalPage::NewTab.url(), OpenOptions::foreground());
        }
        self.session_dirty = true;
    }

    pub fn reopen_closed_tab(&mut self, window: WindowId) {
        let Some(w) = self.window_mut(window) else { return };
        let Some(id) = w.strip.reopen_closed() else { return };
        let url = w.strip.get(id).map(|t| t.url.clone()).unwrap_or_default();
        w.tabs.insert(id, TabState::new(Some(url)));
        hot::register(id.0, Role::Tab { window, tab: id }, w.private);
        self.activate_tab(window, id);
    }

    pub fn navigate_active(&mut self, window: WindowId, url: &str) {
        let Some(w) = self.window_mut(window) else { return };
        let Some(tab) = w.active_tab() else { return };
        w.flyout.hide();
        if let Some(t) = w.strip.get_mut(tab) {
            t.url = url.to_owned();
        }
        match w.tabs.get_mut(&tab) {
            Some(state) if state.view.is_some() => {
                state.crashed = false;
                let v = state.view.clone().unwrap_or_else(|| unreachable!());
                load(tab.0, &v, url);
                v.focus();
            }
            Some(state) => {
                state.pending_url = Some(url.to_owned());
                self.ensure_view(window, tab);
            }
            None => {}
        }
    }

    /// Finds the window and tab that own a view key.
    pub fn locate(&self, key: ViewKey) -> Option<(WindowId, TabId)> {
        match hot::role(key)? {
            Role::Tab { window, tab } => Some((window, tab)),
            _ => None,
        }
    }

    // ───────────────────────────── Tab events ─────────────────────────────

    pub fn on_tab_event(&mut self, window: WindowId, tab: TabId, event: ViewEvent) {
        let private = self.window(window).is_some_and(|w| w.private);
        // Clicking into the other half of a split makes it the active tab.
        if matches!(event, ViewEvent::GotFocus) {
            let switch = self.window(window).is_some_and(|w| {
                w.split_visible() && w.active_tab() != Some(tab) && w.split.is_some_and(|s| s.left == tab || s.right == tab)
            });
            if switch {
                self.activate_tab(window, tab);
            }
            return;
        }
        // A new page in a tab starts with nothing playing.
        if matches!(event, ViewEvent::ContentLoading) && self.media.forget(tab.0) {
            self.media_dirty = true;
        }
        let dark_sites = self.dark_sites();
        let page_bg = crate::theme::page_rgba(&self.settings, private);
        let default_zoom = f64::from(self.settings.appearance.zoom_percent) / 100.0;
        let mut zoom_record: Option<(String, u32)> = None;
        let site_zoom = match &event {
            ViewEvent::SourceChanged { uri } => {
                let host = zoom_host(uri);
                Some((host.clone(), self.settings.appearance.site_zoom.get(&host).map_or(default_zoom, |p| f64::from(*p) / 100.0)))
            }
            _ => None,
        };
        let Some(w) = self.window_mut(window) else { return };
        let active = w.strip.active() == Some(tab);
        let mut record: Option<(String, String)> = None;
        // Mizu's colour shows while a page is on its way. A site without a background of its own
        // expects white behind its black text, so it gets white once its document is there
        // (not earlier: a dark site must not flash).
        if let (ViewEvent::ContentLoading | ViewEvent::DomContentLoaded, Some(v)) = (&event, w.tabs.get(&tab).and_then(|t| t.view.as_ref())) {
            let ours = matches!(event, ViewEvent::ContentLoading) || mizu_core::internal::is_internal_url(&v.source());
            v.set_background(if ours { page_bg } else { [255; 4] });
        }
        if let (ViewEvent::ContentLoading, Some(t)) = (&event, w.tabs.get_mut(&tab)) {
            t.follow_dark(&dark_sites);
        }
        let mut session_dirty = false;
        let mut tile_icon = None;
        let mut title_update: Option<(String, String)> = None;
        {
            let Some(state) = w.tabs.get_mut(&tab) else { return };
            match event {
                ViewEvent::SourceChanged { uri } => {
                    if let Some(t) = w.strip.get_mut(tab) {
                        t.url = uri;
                    }
                    // Per-site zoom: a different site gets its own zoom (or the default).
                    if let Some((host, z)) = site_zoom {
                        if host != state.zoom_host {
                            state.zoom_host = host;
                            if (state.zoom - z).abs() > 0.004 {
                                if let Some(v) = &state.view {
                                    v.set_zoom(z);
                                }
                            }
                            state.zoom = z;
                        }
                    }
                    if active && !w.flyout.is_open(FlyoutKind::Omnibox) {
                        w.flyout.hide();
                    }
                    session_dirty = true;
                }
                ViewEvent::TitleChanged { title } => {
                    let url = w.strip.get(tab).map(|t| t.url.clone()).unwrap_or_default();
                    if let Some(t) = w.strip.get_mut(tab) {
                        t.title = title.clone();
                    }
                    if active {
                        crate::window::set_title(w.hwnd, &format!("{title} – Mizu"));
                    }
                    title_update = Some((url, title));
                }
                ViewEvent::HistoryChanged { can_go_back, can_go_forward } => {
                    state.can_go_back = can_go_back;
                    state.can_go_forward = can_go_forward;
                }
                ViewEvent::NavigationStarting => {
                    if !state.loading {
                        state.progress = 0.1;
                    }
                    state.loading = true;
                }
                ViewEvent::ContentLoading => {
                    state.loading = true;
                    state.progress = state.progress.max(0.35);
                    state.crashed = false;
                    state.favicon = None;
                }
                ViewEvent::NavigationCompleted { success, http_status, web_error, .. } => {
                    let attempt = hot::with(|h| {
                        if success {
                            h.https_pending.remove(&tab.0);
                            None
                        } else if crate::https::is_failure(web_error) {
                            h.https_pending.remove(&tab.0)
                        } else {
                            None
                        }
                    })
                    .flatten();
                    if let Some(http) = attempt {
                        let key = tab.0;
                        queue::with_app(move |_| {
                            let target = format!("mizu://blocked/?kind=http&url={}", url::form_urlencoded::byte_serialize(http.as_bytes()).collect::<String>());
                            if let Some(v) = hot::view(key) {
                                hot::allow_internal(key);
                                v.navigate(&target);
                            }
                        });
                    }
                    state.loading = false;
                    state.progress = 1.0;
                    if let Some(started) = hot::with(|h| h.nav_started.remove(&tab.0)).flatten() {
                        let ms = started.elapsed().as_millis();
                        let host = w.strip.get(tab).and_then(|t| mizu_core::omnibox::host_of(&t.url)).unwrap_or_default();
                        if ms >= 8000 {
                            tracing::warn!(host, ms, success, "slow page load");
                        } else {
                            tracing::info!(host, ms, success, "page loaded");
                        }
                    }
                    state.http_status = http_status;
                    let url = w.strip.get(tab).map(|t| t.url.clone()).unwrap_or_default();
                    let title = w.strip.get(tab).map(|t| t.title.clone()).unwrap_or_default();
                    // 14: the user went on before everything had loaded. The page was seen.
                    let left = state.shown.take().filter(|_| !success && web_error == 14);
                    if !private {
                        record = match left {
                            Some(old) if old != url => Some((old, String::new())),
                            Some(_) => Some((url, title)),
                            None => success.then_some((url, title)),
                        };
                        tile_icon = record.as_ref().map(|r| r.0.clone()).zip(state.favicon.clone());
                    }
                }
                ViewEvent::DomContentLoaded => {
                    state.shown = w.strip.get(tab).map(|t| t.url.clone());
                    if state.loading {
                        state.progress = state.progress.max(0.75);
                    }
                }
                ViewEvent::FaviconChanged { png } => {
                    state.favicon = png_data_url(&png);
                    let state_icon = state.favicon.clone();
                    let loading = state.loading;
                    let ev = Event::Favicon { id: tab.0, data: state_icon.clone().unwrap_or_default() }.to_json();
                    w.post_chrome(&ev);
                    // While a page loads the address may already be the next one: the icon is
                    // kept when the visit is recorded.
                    if !private && !loading {
                        tile_icon = w.strip.get(tab).map(|t| t.url.clone()).zip(state_icon);
                    }
                }
                ViewEvent::AudioChanged { playing, muted } => {
                    state.audible = playing;
                    state.muted = muted;
                }
                ViewEvent::FullscreenChanged { fullscreen } => {
                    if active {
                        w.set_fullscreen(None, Some(fullscreen));
                    }
                }
                ViewEvent::ProcessFailed { unresponsive, description } => {
                    tracing::warn!(tab = tab.0, unresponsive, description, "tab process failed");
                    state.crashed = true;
                    state.loading = false;
                }
                ViewEvent::CloseRequested => {
                    queue::with_app(move |a| a.close_tab(window, tab));
                }
                ViewEvent::StatusText { .. } | ViewEvent::GotFocus => {}
                ViewEvent::ZoomChanged { factor } => {
                    tracing::debug!(tab = tab.0, factor, host = %state.zoom_host, "zoom changed");
                    state.zoom = factor;
                    if !private && !state.zoom_host.is_empty() {
                        zoom_record = Some((state.zoom_host.clone(), (factor * 100.0).round() as u32));
                    }
                }
            }
        }
        w.state_dirty = true;
        if session_dirty {
            self.session_dirty = true;
        }
        if let Some((host, pct)) = zoom_record {
            let map = &mut self.settings.appearance.site_zoom;
            let changed = if pct == self.settings.appearance.zoom_percent {
                map.remove(&host).is_some()
            } else {
                map.insert(host, pct.clamp(25, 500)) != Some(pct)
            };
            if changed {
                self.persist_settings();
            }
        }
        if let Some((url, icon)) = tile_icon {
            let _ = self.storage.set_site_icon(&url, &icon);
        }
        if let Some((url, title)) = record {
            if !url.is_empty() {
                let _ = self.storage.record_visit(&url, &title);
            }
        }
        if let Some((url, title)) = title_update {
            if !private {
                let _ = self.storage.update_history_title(&url, &title);
            }
        }
    }

    // ───────────────────────────── State for the chrome ─────────────────────────────

    pub fn push_window_state(&mut self, id: WindowId) {
        // The bookmarks bar rarely changes; it is cached and invalidated by bookmark edits.
        if self.bookmarks_bar.is_none() {
            self.bookmarks_other = self.storage.bookmark_children(mizu_storage::OTHER_BOOKMARKS_ID).map(|c| c.len()).unwrap_or(0);
            self.bookmarks_bar = Some(
                self.storage
                    .bookmark_children(mizu_storage::BOOKMARKS_BAR_ID)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|b| json!({ "id": b.id, "title": b.title, "url": b.url, "kind": b.kind }))
                    .collect(),
            );
        }
        let bookmarks: Vec<serde_json::Value> = if self.settings.appearance.show_bookmarks_bar {
            self.bookmarks_bar.clone().unwrap_or_default()
        } else {
            Vec::new()
        };
        let (dl_active, dl_progress) = self.downloads.summary();
        let (media_count, media_playing) = self.media.summary(self.window(id).is_some_and(|w| w.private));
        let session_blocked = hot::with(|h| h.stats.session_blocked).unwrap_or(0);
        let tree = self.settings.tabs.tree_tabs;
        let Some(w) = self.window(id) else { return };
        let active = w.active_tab();
        let tabs: Vec<serde_json::Value> = w
            .strip
            .tabs()
            .iter()
            .map(|t| {
                let s = w.tabs.get(&t.id);
                json!({
                    "id": t.id.0,
                    "title": if t.title.is_empty() { tab_fallback_title(&t.url) } else { t.title.clone() },
                    "url": t.url,
                    "pinned": t.pinned,
                    "group": t.group,
                    "space": t.space,
                    "depth": if tree { w.strip.depth(t.id).min(6) } else { 0 },
                    "kids": if tree { w.strip.children_count(t.id) } else { 0 },
                    "tree_collapsed": tree && t.tree_collapsed,
                    "tree_hidden": tree && w.strip.tree_hidden(t.id),
                    "away": t.away_from_pin(),
                    "loading": s.is_some_and(|s| s.loading),
                    "audible": s.is_some_and(|s| s.audible),
                    "muted": s.is_some_and(|s| s.muted),
                    "crashed": s.is_some_and(|s| s.crashed),
                    "sleeping": s.is_some_and(|s| s.sleeping || (s.view.is_none() && !s.creating)),
                    "has_favicon": s.is_some_and(|s| s.favicon.is_some()),
                    "internal": is_internal_url(&t.url),
                })
            })
            .collect();
        let nav = active.and_then(|tab| {
            let t = w.strip.get(tab)?;
            let s = w.tabs.get(&tab)?;
            let key = tab.0;
            let blocked = hot::with(|h| h.page_blocked.get(&key).map_or(0, |p| p.total)).unwrap_or(0);
            let shield_on = self.settings.privacy.content_blocking
                && !hot::with(|h| crate::shield::allowlisted(&h.allowlist, &t.url)).unwrap_or(false);
            let security = if is_internal_url(&t.url) {
                "internal"
            } else if t.url.starts_with("https://") {
                "secure"
            } else if t.url.starts_with("http://") {
                "insecure"
            } else if t.url.starts_with("file:") {
                "file"
            } else {
                "other"
            };
            let bookmarked = !w.private && self.storage.find_bookmark_by_url(&t.url).ok().flatten().is_some();
            let display = if t.url.starts_with("mizu://newtab") { String::new() } else { t.url.clone() };
            Some(json!({
                "url": t.url,
                "display": display,
                "host": mizu_core::omnibox::host_of(&t.url).unwrap_or_default(),
                "can_go_back": s.can_go_back,
                "can_go_forward": s.can_go_forward,
                "loading": s.loading,
                "progress": s.progress,
                "security": security,
                "bookmarked": bookmarked,
                "zoom": (s.zoom * 100.0).round(),
                "zoom_default": self.settings.appearance.zoom_percent,
                "blocked": blocked,
                "shield": shield_on,
                "crashed": s.crashed,
                "store_extension": !w.private && crate::extensions::parse_store_url(&t.url).is_some(),
                "logins": if self.settings.privacy.password_manager {
                    mizu_core::omnibox::origin_of(&t.url)
                        .filter(|o| o.starts_with("http"))
                        .and_then(|o| self.storage.count_logins_for_origin(&o).ok())
                        .unwrap_or(0)
                } else {
                    0
                },
            }))
        });
        let state = json!({
            "private": w.private,
            "maximized": w.is_maximized(),
            "fullscreen": w.fullscreen.active(),
            "active": active.map(|t| t.0),
            "tabs": tabs,
            "nav": nav,
            "bookmarks": bookmarks,
            "bookmarks_other": if self.settings.appearance.show_bookmarks_bar { self.bookmarks_other } else { 0 },
            "closed": w.strip.closed_tabs().count(),
            "downloads": { "active": dl_active, "progress": dl_progress, "any": !self.downloads.items.is_empty() },
            "media": { "count": media_count, "playing": media_playing, "on": self.settings.media.media_hub },
            "app": self.window(id).is_some_and(|w| w.app),
            "groups": self.window(id).map(|w| w.strip.groups().to_vec()).unwrap_or_default(),
            "split": self.window(id).and_then(|w| w.split).map(|s| json!([s.left.0, s.right.0])),
            "spaces": self.window(id).map(|w| w.strip.spaces().to_vec()).unwrap_or_default(),
            "active_space": self.window(id).map(|w| w.strip.active_space()),
            "shield": { "session": session_blocked },
            "menu_open": self.window(id).is_some_and(|w| w.menu_open),
            "update": match &self.update {
                crate::update::UpdateState::Ready { version, .. } => serde_json::Value::String(version.clone()),
                _ => serde_json::Value::Null,
            },
            "update_progress": match &self.update {
                crate::update::UpdateState::Downloading { version, received, total, .. } => {
                    json!({ "version": version, "progress": if *total > 0 { *received as f64 / *total as f64 } else { 0.0 } })
                }
                _ => serde_json::Value::Null,
            },
        });
        let ev = Event::State { state }.to_json();
        if let Some(w) = self.window_mut(id) {
            w.state_dirty = false;
            // Loading pages mark the window dirty many times over; most of those updates carry
            // nothing the toolbar shows.
            if w.last_state != ev {
                w.post_chrome(&ev);
                w.last_state = ev;
            }
        }
    }

    // ───────────────────────────── Background tabs ─────────────────────────────

    pub fn sleep_background_tabs(&mut self) {
        let efficiency = self.settings.performance.efficiency_mode;
        for w in &mut self.windows {
            // Both halves of a split on screen count as active.
            let shown = w.split.filter(|_| w.split_visible()).map(|s| [s.left, s.right]);
            let active = w.strip.active();
            for (id, s) in &mut w.tabs {
                if shown.is_some_and(|x| x.contains(id)) {
                    continue;
                }
                let idle = s.last_active.elapsed() >= LOW_MEMORY_AFTER;
                if efficiency && Some(*id) != active && !s.low_memory && !s.audible && idle {
                    if let Some(v) = &s.view {
                        v.set_low_memory(true);
                        s.low_memory = true;
                    }
                }
            }
        }
        if !self.settings.tabs.sleeping_tabs {
            return;
        }
        let after = Duration::from_secs(u64::from(self.settings.tabs.sleep_after_minutes) * 60);
        for w in &mut self.windows {
            let shown = w.split.filter(|_| w.split_visible()).map(|s| [s.left, s.right]);
            let active = w.strip.active();
            let mut changed = false;
            for (id, s) in &mut w.tabs {
                if Some(*id) == active || shown.is_some_and(|x| x.contains(id)) || s.sleeping || s.audible || s.loading {
                    continue;
                }
                if let Some(v) = &s.view {
                    if s.last_active.elapsed() >= after {
                        v.suspend();
                        s.sleeping = true;
                        changed = true;
                    }
                }
            }
            if changed {
                w.state_dirty = true;
            }
        }
    }

    // ───────────────────────────── Pop-ups ─────────────────────────────

    pub fn on_new_window_request(&mut self, key: ViewKey, req: NewWindowRequest) {
        let Some((window, opener)) = self.locate(key) else {
            req.block();
            return;
        };
        if !req.user_initiated && self.settings.security.block_unrequested_popups {
            tracing::info!(uri = req.uri, "blocked pop-up without user gesture");
            if let Some(w) = self.window(window) {
                w.post_chrome(&Event::Toast { message: "Pop-up blocked".into() }.to_json());
            }
            req.block();
            return;
        }
        let activate = self.settings.tabs.switch_to_new_tabs_from_links || req.uri.is_empty() || req.uri == "about:blank";
        let opts = OpenOptions { activate, popup: true, load_now: true, adjacent: true, parent: Some(opener) };
        let url = req.uri.clone();
        if let Some(tab) = self.open_tab(window, url, opts) {
            if let Some(state) = self.window_mut(window).and_then(|w| w.tabs.get_mut(&tab)) {
                match &state.view {
                    Some(v) => req.complete_with(v),
                    None => state.pending_new_window = Some(req),
                }
            }
        }
    }

    // ───────────────────────────── Permissions ─────────────────────────────

    pub fn on_permission_request(&mut self, key: ViewKey, request: PermissionRequest) {
        let Some((window, tab)) = self.locate(key) else {
            request.respond(Some(false));
            return;
        };
        let kind = map_permission(request.kind);
        let origin = mizu_core::omnibox::origin_of(&request.uri).unwrap_or_default();
        let private = self.window(window).is_some_and(|w| w.private);

        if is_internal_url(&request.uri) || origin.is_empty() {
            request.respond(Some(false));
            return;
        }
        match kind.default_policy() {
            PermissionDefault::Allow => return request.respond(Some(true)),
            PermissionDefault::Block => return request.respond(Some(false)),
            PermissionDefault::Ask => {}
        }
        if let Some(&allow) = self.session_permissions.get(&(origin.clone(), kind.as_str().to_owned())) {
            return request.respond(Some(allow));
        }
        if !private {
            if let Ok(Some(state)) = self.storage.permission(&origin, kind.as_str()) {
                return request.respond(Some(state == PermissionState::Allow));
            }
        }
        let id = PromptId::next().0;
        self.prompts.insert(id, PendingPermission { window, tab, origin, kind, request });
        self.show_next_prompt(window);
    }

    pub fn show_next_prompt(&mut self, window: WindowId) {
        let Some(w) = self.window(window) else { return };
        if w.flyout.prompt_id.is_some() {
            return;
        }
        let active = w.active_tab();
        let next = self
            .prompts
            .iter()
            .filter(|(_, p)| p.window == window && Some(p.tab) == active)
            .map(|(id, _)| *id)
            .min();
        let Some(id) = next else { return };
        let p = &self.prompts[&id];
        let data = json!({
            "prompt_id": id,
            "origin": p.origin,
            "host": mizu_core::omnibox::host_of(&p.origin).unwrap_or_default(),
            "kind": p.kind.as_str(),
            "description": p.kind.description(),
            "private": w.private,
        });
        let anchor = w.omnibox_anchor;
        self.show_flyout(window, FlyoutKind::Permission, mizu_ui::Anchor { width: 1.0, ..anchor }, data, None);
        if let Some(w) = self.window_mut(window) {
            w.flyout.prompt_id = Some(id);
        }
    }

    pub fn answer_prompt(&mut self, prompt_id: u64, allow: bool, remember: bool) {
        let Some(p) = self.prompts.remove(&prompt_id) else { return };
        let private = self.window(p.window).is_some_and(|w| w.private);
        if remember && !private {
            let state = if allow { PermissionState::Allow } else { PermissionState::Block };
            let _ = self.storage.set_permission(&p.origin, p.kind.as_str(), state);
        } else if remember {
            self.session_permissions.insert((p.origin.clone(), p.kind.as_str().to_owned()), allow);
        }
        p.request.respond(Some(allow));
        let window = p.window;
        if let Some(w) = self.window_mut(window) {
            w.flyout.prompt_id = None;
            w.flyout.hide();
        }
        self.show_next_prompt(window);
    }

    // ───────────────────────────── Downloads ─────────────────────────────

    pub fn on_download_starting(&mut self, key: ViewKey, download: Download) {
        let located = self.locate(key);
        let private = located.and_then(|(w, _)| self.window(w)).is_some_and(|w| w.private);
        let dir = if self.settings.downloads.directory.is_empty() {
            crate::downloads::default_dir()
        } else {
            std::path::PathBuf::from(&self.settings.downloads.directory)
        };
        let _ = std::fs::create_dir_all(&dir);
        let suggested = download.suggested_path();
        let file_name = std::path::Path::new(&suggested)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| "download".into());
        let target = crate::downloads::unique_path(&dir, &file_name);
        let target = target.to_string_lossy().into_owned();

        // Tabs opened only to retry a download close themselves.
        if let Some((window, tab)) = located {
            let close = self
                .window(window)
                .and_then(|w| w.tabs.get(&tab))
                .is_some_and(|t| t.close_if_download && !t.can_go_back);
            if close {
                queue::with_app(move |a| a.close_tab(window, tab));
            }
        }

        if self.settings.downloads.ask_where_to_save {
            let owner = located.and_then(|(w, _)| self.window(w)).map(|w| w.hwnd).unwrap_or_default();
            queue::outside(move || match crate::dialogs::save_file(owner, &target) {
                Some(path) => {
                    download.accept(Some(&path));
                    queue::with_app(move |a| a.track_download(download, private));
                }
                None => download.reject(),
            });
            return;
        }
        download.accept(Some(&target));
        self.track_download(download, private);
    }

    fn track_download(&mut self, download: Download, private: bool) {
        let storage = if private { None } else { Some(&self.storage) };
        self.downloads.start(download, private, storage);
        // The chrome opens its downloads panel itself when `open_panel_on_start` is set,
        // because only it knows where the downloads button is.
        if self.settings.downloads.open_panel_on_start {
            let ev = Event::DownloadStarted.to_json();
            if let Some(w) = self.main_window(private).and_then(|id| self.window(id)) {
                w.post_chrome(&ev);
            }
        }
    }

    // ───────────────────────────── Shortcuts ─────────────────────────────

    pub fn on_shortcut(&mut self, key: ViewKey, s: Shortcut) {
        let window = match hot::role(key) {
            Some(Role::Tab { window, .. } | Role::Chrome(window) | Role::Flyout(window)) => window,
            None => return,
        };
        crate::actions::run_shortcut(self, window, s);
    }


    pub fn show_flyout(
        &mut self,
        window: WindowId,
        kind: FlyoutKind,
        anchor: mizu_ui::Anchor,
        data: serde_json::Value,
        tab_id: Option<u64>,
    ) {
        let scale_origin = self.window(window).map(|w| {
            if w.is_maximized() || w.fullscreen.active() { 0 } else { (4.0 * crate::win::dpi_scale(w.hwnd)).round() as i32 }
        });
        let Some(w) = self.window_mut(window) else { return };
        let json = Event::Flyout { kind, data }.to_json();
        let hwnd = w.hwnd;
        w.flyout.open(hwnd, scale_origin.unwrap_or(0), kind, anchor, &json);
        w.flyout.tab_id = tab_id;
    }

    pub fn current_url(&self, window: WindowId) -> Option<String> {
        let w = self.window(window)?;
        w.strip.get(w.active_tab()?).map(|t| t.url.clone())
    }
}

/// Navigates a view, granting internal-page access when the target is internal.
pub fn load(key: ViewKey, view: &View, url: &str) {
    if is_internal_url(url) {
        hot::allow_internal(key);
    }
    view.navigate(url);
}

fn tab_fallback_title(url: &str) -> String {
    if let Some(p) = InternalPage::from_url(url) {
        return p.title().to_owned();
    }
    mizu_core::omnibox::host_of(url).unwrap_or_else(|| "New Tab".into())
}

fn map_permission(k: mizu_engine::PermissionKind) -> PermissionKind {
    use mizu_engine::PermissionKind as E;
    match k {
        E::Camera => PermissionKind::Camera,
        E::Microphone => PermissionKind::Microphone,
        E::Geolocation => PermissionKind::Geolocation,
        E::Notifications => PermissionKind::Notifications,
        E::ClipboardRead => PermissionKind::ClipboardRead,
        E::MultipleDownloads => PermissionKind::MultipleDownloads,
        E::MidiSysex => PermissionKind::MidiSysex,
        E::WindowManagement => PermissionKind::WindowManagement,
        E::LocalFonts => PermissionKind::LocalFonts,
        E::FileReadWrite => PermissionKind::FileEditing,
        E::Autoplay => PermissionKind::Autoplay,
        E::OtherSensors => PermissionKind::OtherSensors,
        E::Unknown => PermissionKind::Unknown,
    }
}

/// The key per-site zoom is stored under: the web site's host (no "www."), or empty for
/// Mizu's own pages and other addresses (they use the default zoom).
pub fn zoom_host(url: &str) -> String {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return String::new();
    }
    crate::shield::normalize_host(&mizu_core::omnibox::host_of(url).unwrap_or_default())
}
