//! Starting up: command lines from other programs, the first windows, opening windows.

use super::*;

impl App {
    pub(super) fn on_forwarded_launch(&mut self, args: LaunchArgs) {
        if args.urls.is_empty() {
            let id = self.main_window(args.private);
            match id {
                Some(id) => {
                    if let Some(w) = self.window(id) {
                        window::focus_window(w.hwnd);
                    }
                    if !args.private {
                        self.new_window(false, None);
                    }
                }
                None => {
                    self.new_window(args.private, None);
                }
            }
            return;
        }
        let urls: Vec<String> = args
            .urls
            .iter()
            .filter_map(|u| crate::omnibox::resolve_input(&self.settings, u))
            .collect();
        match self.main_window(args.private) {
            Some(id) => {
                for u in urls {
                    self.open_tab(id, u, crate::tabs::OpenOptions::foreground());
                }
                if let Some(w) = self.window(id) {
                    window::focus_window(w.hwnd);
                }
            }
            None => {
                self.new_window(args.private, Some(urls));
            }
        }
    }

    /// Notes the running version; returns the previous one when Mizu was just updated (and
    /// not on a fresh install, where the welcome tour shows instead).
    pub(super) fn note_version(&mut self) -> Option<String> {
        let g = &mut self.settings.general;
        let now = mizu_core::VERSION;
        if g.seen_version == now {
            return None;
        }
        // Copies from before 0.3.6 have no seen_version; a completed tour means a returning user.
        let previous = if g.seen_version.is_empty() { (g.welcome_version > 0).then(String::new) } else { Some(g.seen_version.clone()) };
        g.seen_version = now.to_owned();
        self.persist_settings();
        previous
    }

    pub(super) fn open_initial_windows(&mut self, args: &LaunchArgs) {
        let updated_from = self.note_version();
        // Welcome tour: first run, and once after an update that brings a new tour. It opens
        // alone; the browser window follows when the tour is finished or closed. A launch with
        // a link (from another app) opens the browser at once and leaves the tour for later.
        if !args.private && args.urls.is_empty() && self.settings.general.welcome_version < mizu_settings::WELCOME_VERSION {
            self.pending_startup = Some(args.clone());
            self.open_app_window("mizu://welcome/");
            return;
        }
        self.open_startup_windows(args);
        if let Some(from) = updated_from.filter(|_| self.settings.general.whats_new && !args.private) {
            if let Some(id) = self.main_window(false) {
                let url = if from.is_empty() { "mizu://whatsnew/".to_owned() } else { format!("mizu://whatsnew/?from={from}") };
                tracing::info!(from, "updated: showing what's new");
                self.open_tab(id, url, crate::tabs::OpenOptions::foreground());
            }
        }
    }

    pub(super) fn open_startup_windows(&mut self, args: &LaunchArgs) {
        use mizu_settings::StartupBehavior;
        let urls: Vec<String> = args.urls.iter().filter_map(|u| crate::omnibox::resolve_input(&self.settings, u)).collect();
        if args.private {
            self.new_window(true, Some(urls));
            return;
        }
        let restore = match self.settings.general.startup {
            StartupBehavior::RestoreSession => true,
            _ => self.crashed_last_time && self.settings.general.restore_after_crash,
        };
        let session = if restore { self.previous_session.take() } else { None };
        match session {
            Some(s) if !s.is_empty() => {
                self.restore_session(&s);
                if !urls.is_empty() {
                    if let Some(id) = self.main_window(false) {
                        for u in urls {
                            self.open_tab(id, u, crate::tabs::OpenOptions::foreground());
                        }
                    }
                }
            }
            _ => {
                let initial = if urls.is_empty() {
                    match self.settings.general.startup {
                        StartupBehavior::HomePage => vec![self.settings.general.home_page.clone()],
                        _ => Vec::new(),
                    }
                } else {
                    urls
                };
                self.new_window(false, Some(initial));
            }
        }
    }

    /// Opens a browser window. `urls`: `None` → one new-tab page, `Some([])` → same.
    pub fn new_window(&mut self, private: bool, urls: Option<Vec<String>>) -> WindowId {
        self.new_window_with(private, urls, None, None)
    }

    pub fn new_window_with(
        &mut self,
        private: bool,
        urls: Option<Vec<String>>,
        placement: Option<(i32, i32, i32, i32, bool)>,
        snapshot: Option<&mizu_tabs::WindowSnapshot>,
    ) -> WindowId {
        let id = WindowId::next();
        let app_mode = std::mem::take(&mut self.next_window_app);
        let title = if private { "Mizu – Private" } else { "Mizu" };
        let hwnd = window::create_native(id, title, placement);
        crate::win::apply_backdrop(hwnd, crate::theme::is_dark(&self.settings) || private, self.settings.appearance.translucency && !private);
        let chrome_key = TabId::next().0;
        hot::register(chrome_key, Role::Chrome(id), private);
        let flyout = Flyout::new(hwnd, id);
        hot::register(flyout.key, Role::Flyout(id), private);

        let mut strip = mizu_tabs::TabStrip::new();
        let mut tabs = HashMap::new();
        let mut split = None;
        if let Some(snap) = snapshot {
            strip = mizu_tabs::TabStrip::from_snapshot(snap);
            split = snap.split.and_then(|(l, r, ratio)| {
                let (l, r) = (strip.tabs().get(l)?.id, strip.tabs().get(r)?.id);
                (l != r).then_some(window::Split { left: l, right: r, ratio: ratio.clamp(0.2, 0.8) })
            });
            for t in strip.tabs() {
                tabs.insert(t.id, window::TabState::new(Some(t.url.clone())));
                hot::register(t.id.0, Role::Tab { window: id, tab: t.id }, private);
            }
        }

        self.windows.push(BrowserWindow {
            id,
            hwnd,
            private,
            strip,
            tabs,
            chrome: None,
            chrome_key,
            chrome_ready: false,
            chrome_height: 86.0,
            omnibox_anchor: mizu_ui::Anchor { x: 120.0, y: 44.0, width: 600.0, height: 36.0 },
            flyout,
            fullscreen: Default::default(),
            suggestions: Vec::new(),
            omnibox_query: String::new(),
            state_dirty: true,
            last_state: String::new(),
            closing: false,
            shown: false,
            activated: false,
            created_at: std::time::Instant::now(),
            show_maximized: app_mode || self.settings.general.start_maximized || placement.is_some_and(|p| p.4),
            spare: None,
            preconnected: Vec::new(),
            menu_open: false,
            spare_creating: false,
            sidebar: None,
            sidebar_key: TabId::next().0,
            sidebar_ready: false,
            sidebar_creating: false,
            side_tabs: !app_mode && self.settings.appearance.tab_layout == "side",
            sidebar_collapsed: self.settings.appearance.sidebar_collapsed,
            sidebar_width: f64::from(self.settings.appearance.sidebar_width),
            app: app_mode,
            split,
            split_drag: false,
        });

        self.create_surface_views(id);

        let urls = urls.unwrap_or_default();
        if snapshot.is_none() {
            if urls.is_empty() {
                self.open_tab(id, mizu_core::internal::InternalPage::NewTab.url(), crate::tabs::OpenOptions::foreground());
            } else {
                for (i, u) in urls.into_iter().enumerate() {
                    let mut o = crate::tabs::OpenOptions::foreground();
                    o.activate = i == 0;
                    self.open_tab(id, u, o);
                }
            }
        } else if let Some(active) = self.window(id).and_then(|w| w.active_tab()) {
            self.activate_tab(id, active);
        }
        // The window appears when its UI reports ready (commands::Ready), with a fallback so
        // a slow engine start never leaves Mizu invisible.
        // SAFETY: one-shot timer on our message window.
        unsafe {
            SetTimer(Some(self.msg_hwnd), TIMER_SHOW, 2000, None);
        }
        self.session_dirty = true;
        id
    }
}
