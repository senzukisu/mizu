//! The views around the page (toolbar, sidebar, panels) and what happens to their window:
//! size, focus, theme, closing.

use super::*;

impl App {
    pub(super) fn create_surface_views(&mut self, id: WindowId) {
        let Some(w) = self.window(id) else { return };
        let private = w.private;
        let hwnd = w.hwnd;
        let chrome_key = w.chrome_key;
        let profile = if private { ProfileKind::Private } else { ProfileKind::Normal };
        let base = ViewConfig {
            key: chrome_key,
            profile,
            chrome: true,
            devtools: cfg!(debug_assertions),
            smartscreen: false,
            background: crate::theme::chrome_rgba(&self.settings, private),
            intercept_all: false,
            internal_scheme: mizu_core::internal::SCHEME.into(),
        };
        View::create(&self.engine, hwnd, base, self.handler.clone(), move |res| {
            queue::with_app(move |app| match res {
                Ok(view) => {
                    hot::attach_view(chrome_key, view.clone());
                    view.navigate("mizu://chrome/");
                    match app.window_mut(id) {
                        Some(w) => {
                            w.chrome = Some(view);
                            w.layout();
                        }
                        None => view.close(),
                    }
                }
                Err(e) => {
                    tracing::error!(error = %e, "chrome view failed");
                    // The engine of a previous run was still shutting down with other settings
                    // (after "Restart Mizu"): start once more when it has gone, instead of
                    // leaving a window that cannot show anything.
                    if std::env::var_os("MIZU_RETRIED").is_none() && app.windows.iter().all(|w| !w.chrome_ready) {
                        tracing::warn!("restarting once: the engine could not create the browser view");
                        // SAFETY: only this process reads the variable, before any thread uses it.
                        unsafe { std::env::set_var("MIZU_RETRIED", "1") };
                        RELAUNCH.store(true, std::sync::atomic::Ordering::SeqCst);
                        let ids: Vec<_> = app.windows.iter().map(|w| w.id).collect();
                        for wid in ids {
                            app.close_window(wid);
                        }
                    }
                }
            });
        });
    }

    /// Creates the vertical-tabs sidebar view of a window (if the layout asks for one).
    pub fn ensure_sidebar(&mut self, id: WindowId) {
        let Some(w) = self.window_mut(id) else { return };
        if !w.side_tabs || w.sidebar.is_some() || w.sidebar_creating {
            return;
        }
        w.sidebar_creating = true;
        let (hwnd, key, private) = (w.hwnd, w.sidebar_key, w.private);
        hot::register(key, Role::Chrome(id), private);
        let config = ViewConfig {
            key,
            profile: if private { ProfileKind::Private } else { ProfileKind::Normal },
            chrome: true,
            devtools: cfg!(debug_assertions),
            smartscreen: false,
            background: {
                let [r, g, b] = crate::theme::frame_rgb(&self.settings, private);
                [r, g, b, 0xff]
            },
            intercept_all: false,
            internal_scheme: mizu_core::internal::SCHEME.into(),
        };
        View::create(&self.engine, hwnd, config, self.handler.clone(), move |res| {
            queue::with_app(move |app| match res {
                Ok(view) => {
                    hot::attach_view(key, view.clone());
                    view.navigate("mizu://chrome/?sidebar");
                    match app.window_mut(id) {
                        Some(w) if w.side_tabs => {
                            w.sidebar_creating = false;
                            view.set_visible(false);
                            w.sidebar = Some(view);
                        }
                        Some(w) => {
                            w.sidebar_creating = false;
                            view.close();
                        }
                        None => view.close(),
                    }
                }
                Err(e) => tracing::error!(error = %e, "sidebar view failed"),
            });
        });
    }

    /// Removes the sidebar view (switching back to the top tab strip).
    pub(super) fn remove_sidebar(&mut self, id: WindowId) {
        let Some(w) = self.window_mut(id) else { return };
        if let Some(s) = w.sidebar.take() {
            s.close();
        }
        w.sidebar_ready = false;
        let key = w.sidebar_key;
        w.sidebar_key = TabId::next().0;
        hot::forget(key);
        w.layout();
    }

    /// Creates the flyout's view. Deferred until the chrome is ready so both views do not
    /// compete during startup.
    pub fn create_flyout_view(&mut self, id: WindowId) {
        let Some(w) = self.window(id) else { return };
        if w.flyout.view.is_some() || w.flyout.creating {
            return;
        }
        let private = w.private;
        let flyout_hwnd = w.flyout.hwnd;
        let flyout_key = w.flyout.key;
        let base = ViewConfig {
            key: flyout_key,
            profile: if private { ProfileKind::Private } else { ProfileKind::Normal },
            chrome: true,
            devtools: cfg!(debug_assertions),
            smartscreen: false,
            background: [0, 0, 0, 0],
            intercept_all: false,
            internal_scheme: mizu_core::internal::SCHEME.into(),
        };
        if let Some(w) = self.window_mut(id) {
            w.flyout.creating = true;
        }
        let flyout_cfg = ViewConfig {
            key: flyout_key,
            background: {
                let [r, g, b] = crate::theme::frame_rgb(&self.settings, private);
                [r, g, b, 0xff]
            },
            ..base
        };
        View::create(&self.engine, flyout_hwnd, flyout_cfg, self.handler.clone(), move |res| {
            queue::with_app(move |app| match res {
                Ok(view) => {
                    hot::attach_view(flyout_key, view.clone());
                    view.navigate("mizu://flyout/");
                    match app.window_mut(id) {
                        Some(w) => w.flyout.view = Some(view),
                        None => view.close(),
                    }
                }
                Err(e) => tracing::error!(error = %e, "flyout view failed"),
            });
        });
    }

    pub fn on_window_resized(&mut self, id: WindowId) {
        if let Some(w) = self.window_mut(id) {
            w.layout();
            w.flyout.hide();
            w.state_dirty = true;
        }
        self.session_dirty = true;
    }

    pub fn on_window_moved(&mut self, id: WindowId) {
        if let Some(w) = self.window_mut(id) {
            if let Some(c) = &w.chrome {
                c.notify_parent_moved();
            }
            if let Some(v) = w.active_view() {
                v.notify_parent_moved();
            }
            w.flyout.hide();
        }
        self.session_dirty = true;
    }

    pub fn on_window_activated(&mut self, id: WindowId, active: bool) {
        // Focus moves into the page only when the window really becomes active. Moving
        // focus itself produces activation messages, so reacting to every WM_ACTIVATE (or
        // to activations of a still-hidden window) loops forever: the window never
        // appears, timers starve, and Explorer stalls waiting for us.
        let Some(w) = self.window_mut(id) else { return };
        if !w.shown {
            return;
        }
        let was_active = std::mem::replace(&mut w.activated, active);
        if !active || was_active {
            return;
        }
        {
            // Most recently used window last, so `main_window` finds it.
            if let Some(pos) = self.windows.iter().position(|w| w.id == id) {
                let w = self.windows.remove(pos);
                self.windows.push(w);
            }
            if let Some(w) = self.window(id) {
                if !w.flyout.is_open(mizu_ui::protocol::FlyoutKind::Omnibox) {
                    if let Some(v) = w.active_view() {
                        v.focus();
                    }
                }
            }
        }
    }

    pub fn flyout_deactivated(&mut self, id: WindowId) {
        let pending_prompt = self.window_mut(id).and_then(|w| {
            let p = w.flyout.prompt_id.take();
            w.flyout.hide();
            p
        });
        if let Some(pid) = pending_prompt {
            // Dismissed by clicking elsewhere: deny once, do not remember.
            if let Some(p) = self.prompts.remove(&pid) {
                p.request.respond(Some(false));
            }
            self.show_next_prompt(id);
        }
    }

    pub fn on_system_theme_changed(&mut self) {
        if self.settings.appearance.theme == mizu_settings::Theme::System {
            self.apply_settings_to_surfaces();
        }
    }

    pub fn request_close_window(&mut self, id: WindowId) {
        let Some(w) = self.window(id) else { return };
        let count = w.strip.len();
        let needs_confirm = count > 1
            && self.settings.general.confirm_close_multiple_tabs
            && self.windows.len() == 1
            && w.flyout.ready;
        if !needs_confirm {
            self.close_window(id);
            return;
        }
        let restore = !w.private && self.settings.general.startup == mizu_settings::StartupBehavior::RestoreSession;
        let data = serde_json::json!({
            "title": format!("Close {count} tabs?"),
            "message": if w.private {
                "Private tabs and their data will be gone for good.".to_owned()
            } else if restore {
                "They will be reopened the next time you start Mizu.".to_owned()
            } else {
                "You can reopen them from History.".to_owned()
            },
            "confirm": "Close Mizu",
            "can_skip": true,
        });
        self.show_confirm(id, ConfirmKind::CloseWindow, data);
    }

    /// Shows the centred confirmation flyout in window `id`.
    pub fn show_confirm(&mut self, id: WindowId, kind: ConfirmKind, data: serde_json::Value) {
        let Some(w) = self.window(id) else { return };
        let width = crate::win::client_rect(w.hwnd).right as f64 / crate::win::dpi_scale(w.hwnd);
        let anchor = mizu_ui::Anchor { x: width / 2.0, y: 60.0, width: 0.0, height: 0.0 };
        self.pending_confirm = Some((id, kind));
        self.show_flyout(id, mizu_ui::protocol::FlyoutKind::Confirm, anchor, data, None);
    }

    pub fn close_window(&mut self, id: WindowId) {
        // Closing the welcome window counts as having seen the tour; the browser window it
        // held back opens now.
        if self.window(id).is_some_and(|w| w.app) {
            if self.settings.general.welcome_version < mizu_settings::WELCOME_VERSION {
                self.settings.general.welcome_version = mizu_settings::WELCOME_VERSION;
                self.persist_settings();
            }
            if let Some(args) = self.pending_startup.take() {
                self.open_startup_windows(&args);
            }
        }
        let normal_remaining = self.windows.iter().filter(|w| !w.private && !w.app && w.id != id).count();
        let is_private = self.window(id).is_some_and(|w| w.private);
        if !is_private && normal_remaining == 0 {
            // Keep session cookies for the restored session; close once they are saved.
            let view = self.window(id).and_then(|w| w.chrome.clone());
            if self.save_session_cookies_then(view, move |a| a.close_window(id)) {
                return;
            }
            // Last normal window: remember it for "restore session".
            self.save_session();
            self.quitting_session_saved();
        }
        let Some(pos) = self.windows.iter().position(|w| w.id == id) else { return };
        let mut w = self.windows.remove(pos);
        w.closing = true;
        for (tab, state) in w.tabs.drain() {
            if let Some(v) = state.view {
                v.close();
            }
            hot::forget(tab.0);
        }
        if let Some(c) = w.chrome.take() {
            c.close();
        }
        if let Some(s) = w.spare.take() {
            s.close();
        }
        if let Some(s) = w.sidebar.take() {
            s.close();
        }
        hot::forget(w.sidebar_key);
        hot::forget(w.chrome_key);
        hot::forget(w.flyout.key);
        w.flyout.destroy();
        window::destroy_native(w.hwnd);
        self.prompts.retain(|_, p| p.window != id);

        if is_private && !self.windows.iter().any(|w| w.private) {
            // InPrivate engine data is discarded by the engine with its last view; drop our
            // in-memory traces too.
            self.session_permissions.clear();
            self.downloads.forget_private();
            tracing::info!("last private window closed, private session discarded");
        }
        if self.windows.is_empty() {
            self.quitting = true;
            // SAFETY: ends the message loop.
            unsafe { PostQuitMessage(0) };
        } else {
            self.session_dirty = true;
        }
    }

    pub(super) fn quitting_session_saved(&mut self) {
        self.session_dirty = false;
    }

    /// Re-applies appearance and engine settings everywhere after a change.
    pub fn apply_settings_to_surfaces(&mut self) {
        self.refresh_dark_sites();
        let ui = crate::theme::ui_settings(&self.settings);
        let ev = Event::Settings { settings: ui }.to_json();
        let dark = crate::theme::is_dark(&self.settings);
        let side = self.settings.appearance.tab_layout == "side";
        let collapsed = self.settings.appearance.sidebar_collapsed;
        let width = self.settings.appearance.sidebar_width;
        let ids: Vec<WindowId> = self.windows.iter().map(|w| w.id).collect();
        for id in ids {
            let Some(w) = self.window_mut(id) else { continue };
            let changed = w.side_tabs != side;
            w.side_tabs = side;
            w.sidebar_collapsed = collapsed;
            w.sidebar_width = f64::from(width);
            w.layout();
            if changed {
                if side {
                    self.ensure_sidebar(id);
                } else {
                    self.remove_sidebar(id);
                }
            }
        }
        for w in &mut self.windows {
            crate::win::apply_backdrop(w.hwnd, dark || w.private, self.settings.appearance.translucency && !w.private);
            if let Some(c) = &w.chrome {
                c.set_background(crate::theme::chrome_rgba(&self.settings, w.private));
                c.post_json(&ev);
            }
            if let Some(f) = &w.flyout.view {
                f.post_json(&ev);
            }
            if let Some(s) = &w.sidebar {
                s.post_json(&ev);
            }
            for t in w.tabs.values() {
                if let Some(v) = &t.view {
                    crate::tabs::apply_view_settings(&self.settings, v);
                }
            }
            // Profile-wide settings: once per profile through any of its views.
            let slot = usize::from(w.private);
            match w.tabs.values().find_map(|t| t.view.as_ref()) {
                Some(v) => {
                    crate::tabs::apply_profile_settings(&self.settings, v, w.private);
                    self.profile_settings_applied[slot] = true;
                }
                None => self.profile_settings_applied[slot] = false,
            }
            w.state_dirty = true;
            // SAFETY: repaint our own window with the new frame colour.
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.hwnd), None, true);
            }
        }
        crate::internal::broadcast_to_pages(self, "", &ev);
        hot::with(|h| {
            h.content_blocking = self.settings.privacy.content_blocking;
            h.global_privacy_control = self.settings.privacy.global_privacy_control;
            h.https_first = self.settings.privacy.https_first;
            h.strip_tracking = self.settings.privacy.strip_tracking;
            h.fingerprinting = self.settings.privacy.fingerprinting != "off";
            h.fp_strict = self.settings.privacy.fingerprinting == "strict";
            h.fp_exceptions = self.settings.privacy.fingerprint_exceptions.iter().map(|x| crate::https::site(x)).collect();
            // Session exceptions (a site that redirected back to HTTP) are kept.
            h.http_allowed.extend(self.settings.privacy.http_allowed.iter().map(|x| crate::https::site(x)));
            h.theme_attrs = crate::theme::html_attrs(&self.settings);
            h.password_capture = self.settings.privacy.password_manager;
            h.pip_button = self.settings.media.pip_button;
            h.pip_config = crate::scripts::pip_config(&self.settings.media);
            h.page_tweaks = crate::scripts::PageTweaks::new(&self.settings);
            h.media_hub = self.settings.media.media_hub;
            h.media_player = crate::players::chosen(&self.settings.media.player);
            h.mizu_page_menu = self.settings.appearance.mizu_page_menu;
            h.ui_ru = crate::theme::ui_language(&self.settings) == "ru";
            h.site_volumes = self.settings.media.site_volumes.iter().map(|(k, v)| (k.clone(), *v)).collect();
            h.bindings = crate::shortcuts::Bindings::build(&self.settings.shortcuts);
            h.allowlist = self.settings.privacy.allowlist.iter().map(|x| crate::shield::normalize_host(x)).collect();
        });
        // Fingerprinting defence: re-register the lasting script when its inputs changed.
        let base = hot::with(|h| crate::scripts::fingerprint_base_script(h)).flatten();
        if base != self.fp_base_last {
            self.fp_base_last = base.clone();
            for w in &self.windows {
                for v in w.tabs.values().filter_map(|t| t.view.as_ref()).chain(w.spare.as_ref()) {
                    v.set_base_script(base.clone(), || {});
                }
            }
        }
    }
}
