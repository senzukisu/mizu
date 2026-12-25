//! Messages from UI surfaces and pages → browser actions.
//!
//! Trust model:
//! * the chrome and flyout views (only ever showing `mizu://chrome/` / `mizu://flyout/`) may
//!   send every command;
//! * internal pages (`mizu://settings/` …) may send data commands but not chrome-only ones;
//! * ordinary web pages can only use the userscript channel, validated by token.

use crate::app::App;
use crate::hot::{self, Role};
use crate::queue;
use crate::tabs::OpenOptions;
use mizu_core::ids::{TabId, WindowId};
use mizu_core::internal::{InternalPage, is_internal_url};
use mizu_engine::ViewKey;
use mizu_ui::protocol::{Command, Envelope, FlyoutKind, WindowAction};
use mizu_ui::Event;
use serde_json::{Value, json};
use crate::actions::{commit, open_tabs, post_find_result, with_active_view, reload_tab, zoom, toggle_bookmark, open_url, focus_omnibox, switch_space, move_to_space, preconnect_origin};
use crate::flyout_data::flyout_data;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Chrome,
    Flyout,
    Page,
}

pub fn reply(key: ViewKey, rid: u64, data: Value) {
    if let Some(v) = hot::view(key) {
        v.post_json(&Event::Reply { rid, ok: true, data, error: None }.to_json());
    }
}

pub fn reply_err(key: ViewKey, rid: u64, error: String) {
    if let Some(v) = hot::view(key) {
        v.post_json(&Event::Reply { rid, ok: false, data: Value::Null, error: Some(error) }.to_json());
    }
}

pub fn on_message(app: &mut App, key: ViewKey, source: &str, json: &str) {
    let (window, surface) = match hot::role(key) {
        Some(Role::Chrome(w)) if source.starts_with("mizu://chrome/") => (w, Surface::Chrome),
        Some(Role::Flyout(w)) if source.starts_with("mizu://flyout/") => (w, Surface::Flyout),
        Some(Role::Tab { window, .. }) if is_internal_url(source) => (window, Surface::Page),
        Some(Role::Tab { window, .. }) => {
            // Untrusted web content: userscript channel only.
            let Ok(value) = serde_json::from_str::<Value>(json) else { return };
            if value.get("mizu_pw").is_some() {
                crate::passwords::on_capture(app, key, source, &value);
                return;
            }
            if value.get("mizu_media").is_some() {
                crate::media::on_report(app, key, source, &value);
                return;
            }
            if value.get("mizu_pick").is_some() {
                crate::picker::on_pick(app, key, source, &value);
                return;
            }
            if value.get("mizu_cosmetic").is_some() {
                crate::scripts::on_cosmetic(key, &value);
                return;
            }
            if value.get("mizu_fp").is_some() {
                hot::with(|h| crate::scripts::on_fp_report(h, key, &value));
                return;
            }
            let action = hot::with(|h| crate::scripts::handle_gm_message(h, key, &value));
            if let Some(crate::scripts::GmAction::OpenTab { url, background }) = action {
                let opts = if background { OpenOptions::background() } else { OpenOptions::foreground() };
                app.open_tab(window, url, opts);
            }
            return;
        }
        _ => return,
    };
    let envelope: Envelope = match serde_json::from_str(json) {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!(error = %e, "rejected malformed UI message");
            return;
        }
    };
    if surface == Surface::Page && envelope.command.is_chrome_only() {
        tracing::warn!("internal page attempted a chrome-only command");
        return;
    }
    tracing::debug!(?surface, command = ?envelope.command, "ui command");
    if surface == Surface::Chrome {
        // The toolbar draws some changes ahead of the browser (switching, moving or closing a
        // tab): always answer with the real state, even if nothing changed in the end.
        if let Some(w) = app.window_mut(window) {
            w.last_state.clear();
        }
    }
    crate::internal::set_current_rid(envelope.rid);
    let result = handle(app, window, key, surface, envelope.command);
    crate::internal::set_current_rid(None);
    if let Some(rid) = envelope.rid {
        match result {
            Ok(Some(data)) => reply(key, rid, data),
            Ok(None) => {} // answered asynchronously
            Err(e) => reply_err(key, rid, e),
        }
    }
}

fn ok() -> Result<Option<Value>, String> {
    Ok(Some(Value::Null))
}

type AppTask = Box<dyn FnOnce(&mut App)>;

thread_local! {
    static TEST_LATER: std::cell::RefCell<Option<AppTask>> = const { std::cell::RefCell::new(None) };
}

/// Test hooks only: runs `f` with the app after `ms` milliseconds.
fn test_later(ms: u32, f: impl FnOnce(&mut App) + 'static) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
    unsafe extern "system" fn fire(_: HWND, _: u32, id: usize, _: u32) {
        // SAFETY: a thread timer created below; killed once it fires.
        unsafe {
            let _ = KillTimer(None, id);
        }
        if let Some(f) = TEST_LATER.with(|t| t.borrow_mut().take()) {
            queue::with_app(f);
        }
    }
    TEST_LATER.with(|t| *t.borrow_mut() = Some(Box::new(f)));
    // SAFETY: a thread timer on this (UI) thread, which pumps messages.
    unsafe {
        SetTimer(None, 0, ms, Some(fire));
    }
}

pub fn active_tab(app: &App, window: WindowId) -> Option<TabId> {
    app.window(window).and_then(|w| w.active_tab())
}

pub fn tab_id(raw: u64) -> TabId {
    TabId(raw)
}

#[allow(clippy::too_many_lines)]
pub fn handle(app: &mut App, window: WindowId, key: ViewKey, surface: Surface, cmd: Command) -> Result<Option<Value>, String> {
    match cmd {
        // ── Surfaces ──────────────────────────────────────────────
        Command::Ready => {
            let is_sidebar = app.window(window).is_some_and(|w| w.sidebar_key == key);
            if is_sidebar {
                if let Some(w) = app.window_mut(window) {
                    w.sidebar_ready = true;
                    w.last_state.clear();
                    w.layout();
                    w.state_dirty = true;
                }
            }
            match surface {
                Surface::Chrome if is_sidebar => {}
                Surface::Chrome => {
                    if let Some(w) = app.window_mut(window) {
                        if !w.chrome_ready {
                            let ms = crate::STARTED.get().map_or(0, |t| t.elapsed().as_millis());
                            tracing::info!(ms, tabs = w.strip.len(), "window ready");
                            crate::update::confirm_started();
                            // SAFETY: read only on this thread at start-up.
                            unsafe { std::env::remove_var("MIZU_RETRIED") };
                        }
                        w.chrome_ready = true;
                        w.last_state.clear();
                        w.layout();
                        w.state_dirty = true;
                        w.reveal();
                    }
                    app.create_flyout_view(window);
                    app.ensure_sidebar(window);
                    app.schedule_spare();
                    if let Some(notice) = app.startup_notice.take() {
                        app.toast_all(&notice);
                    }
                }
                Surface::Flyout => {
                    if let Some(w) = app.window_mut(window) {
                        w.flyout.ready = true;
                    }
                    // Test hook: MIZU_TEST_FLYOUT=menu|tab_menu opens that panel once, so its look
                    // can be checked without clicking.
                    if let Some(kind) = std::env::var("MIZU_TEST_FLYOUT").ok().and_then(|k| serde_json::from_value::<FlyoutKind>(json!(k)).ok()) {
                        let at = app.window(window).map(|w| {
                            let rc = crate::win::client_rect(w.hwnd);
                            let scale = crate::win::dpi_scale(w.hwnd);
                            (f64::from(rc.right) / scale, w.active_tab().map(|t| t.0))
                        });
                        if let Some((width, tab)) = at {
                            let (anchor, tab_id) = if kind == FlyoutKind::Menu {
                                (mizu_ui::protocol::Anchor { x: width - 46.0, y: 70.0, width: 32.0, height: 32.0 }, None)
                            } else {
                                (mizu_ui::protocol::Anchor { x: 120.0, y: 30.0, width: 1.0, height: 1.0 }, tab)
                            };
                            let open = move |a: &mut App| {
                                let _ = handle(a, window, key, Surface::Chrome, Command::ShowFlyout { kind, anchor, tab_id });
                            };
                            // MIZU_TEST_FLYOUT_DELAY=<ms> waits first (for panels about the page).
                            match std::env::var("MIZU_TEST_FLYOUT_DELAY").ok().and_then(|d| d.parse::<u32>().ok()) {
                                Some(ms) => test_later(ms, open),
                                None => queue::with_app(open),
                            }
                        }
                    }
                }
                Surface::Page => {}
            }
            Ok(Some(json!({
                "settings": crate::theme::ui_settings(&app.settings),
                "private": app.window(window).is_some_and(|w| w.private),
                "version": mizu_core::VERSION,
            })))
        }
        Command::ChromeMetrics { height, omnibox } => {
            if let Some(w) = app.window_mut(window).filter(|w| w.sidebar_key != key) {
                if (w.chrome_height - height).abs() > 0.5 {
                    w.chrome_height = height.clamp(30.0, 200.0);
                    w.layout();
                }
                w.omnibox_anchor = omnibox;
            }
            ok()
        }
        Command::Window { action } => {
            match action {
                WindowAction::Fullscreen => {
                    if let Some(w) = app.window_mut(window) {
                        let on = !w.fullscreen.browser;
                        w.set_fullscreen(Some(on), None);
                    }
                }
                other => {
                    if let Some(w) = app.window(window) {
                        crate::window::window_action(w.hwnd, other);
                    }
                }
            }
            ok()
        }
        Command::ShowFlyout { kind, mut anchor, tab_id } => {
            tracing::debug!(?kind, "show flyout");
            // The sidebar sits below the toolbar: convert its coordinates to the chrome's.
            if let Some(w) = app.window(window).filter(|w| w.sidebar_key == key) {
                anchor.y += w.chrome_height;
            }
            // Menus and panels toggle: a second click on their button closes them.
            if kind != FlyoutKind::Omnibox {
                if let Some(w) = app.window_mut(window) {
                    if w.flyout.kind == Some(kind) && w.flyout.tab_id == tab_id {
                        w.flyout.hide();
                        return ok();
                    }
                    if let Some((k, t, at)) = w.flyout.last_closed {
                        if k == kind && t == tab_id && at.elapsed() < std::time::Duration::from_millis(350) {
                            w.flyout.last_closed = None;
                            return ok();
                        }
                    }
                }
            }
            let data = flyout_data(app, window, kind, tab_id);
            app.show_flyout(window, kind, anchor, data, tab_id);
            ok()
        }
        Command::SidebarResize { width, commit } => {
            let width = width.clamp(160.0, 520.0).round();
            for w in &mut app.windows {
                if w.side_tabs {
                    w.sidebar_width = width;
                    w.layout();
                }
            }
            if commit {
                app.settings.appearance.sidebar_width = width as u32;
                app.persist_settings();
            }
            ok()
        }
        Command::SidebarToggle => {
            app.settings.appearance.sidebar_collapsed = !app.settings.appearance.sidebar_collapsed;
            app.persist_settings();
            app.apply_settings_to_surfaces();
            ok()
        }
        Command::CloseFlyout => {
            // Closing the page menu without a choice.
            app.page_menu = None;
            if app.pending_password.as_ref().is_some_and(|p| p.window == window) {
                app.pending_password = None;
            }
            let prompt = app.window_mut(window).and_then(|w| {
                let p = w.flyout.prompt_id.take();
                w.flyout.hide();
                p
            });
            if let Some(p) = prompt {
                app.answer_prompt(p, false, false);
            }
            if let Some(v) = app.window(window).and_then(|w| w.active_view()) {
                if surface == Surface::Flyout {
                    v.focus();
                }
            }
            ok()
        }
        Command::FlyoutSize { width, height } => {
            tracing::debug!(width, height, "flyout size");
            if let Some(w) = app.window_mut(window) {
                let hwnd = w.hwnd;
                w.flyout.resize(hwnd, width.clamp(80.0, 900.0), height.clamp(20.0, 900.0));
            }
            ok()
        }

        // ── Tabs ─────────────────────────────────────────────────
        Command::NewTab { url } => {
            let url = url
                .and_then(|u| crate::omnibox::resolve_input(&app.settings, &u))
                .unwrap_or_else(|| InternalPage::NewTab.url());
            app.open_tab(window, url, OpenOptions::foreground());
            focus_omnibox(app, window);
            ok()
        }
        Command::NewWindow { private } => {
            app.new_window(private, None);
            ok()
        }
        Command::CloseTab { id } => {
            app.close_tab(window, tab_id(id));
            ok()
        }
        Command::SplitOpen { tab } => {
            let active = app.window(window).and_then(|w| w.active_tab());
            let Some(active) = active else { return ok() };
            let partner = if active.0 == tab {
                // Split with a new tab: open it next to the active one, then put them side by side.
                app.open_tab(window, InternalPage::NewTab.url(), OpenOptions::background());
                app.window(window).and_then(|w| {
                    let i = w.strip.index_of(active)?;
                    w.strip.tabs().get(i + 1).map(|t| t.id)
                })
            } else {
                Some(tab_id(tab))
            };
            if let (Some(partner), Some(w)) = (partner, app.window_mut(window)) {
                w.split = Some(crate::window::Split { left: active, right: partner, ratio: 0.5 });
                w.state_dirty = true;
            }
            if let Some(p) = partner {
                app.ensure_view(window, p);
            }
            if let Some(w) = app.window(window) {
                w.layout();
            }
            ok()
        }
        Command::SplitSwap => {
            if let Some(w) = app.window_mut(window) {
                if let Some(s) = &mut w.split {
                    std::mem::swap(&mut s.left, &mut s.right);
                    s.ratio = 1.0 - s.ratio;
                }
                w.state_dirty = true;
                w.layout();
            }
            ok()
        }
        Command::SplitClose => {
            if let Some(w) = app.window_mut(window) {
                let active = w.active_tab();
                if let Some(s) = w.split.take() {
                    for t in [s.left, s.right] {
                        if Some(t) != active {
                            if let Some(v) = w.tabs.get(&t).and_then(|x| x.view.clone()) {
                                v.set_visible(false);
                            }
                        }
                    }
                }
                w.state_dirty = true;
                w.layout();
            }
            ok()
        }
        Command::TabTreeToggle { id } => {
            let Some(w) = app.window_mut(window) else { return ok() };
            let before = w.active_tab();
            let now = w.strip.toggle_tree(tab_id(id));
            w.state_dirty = true;
            if let (Some(prev), Some(t)) = (before, now) {
                // The active tab was inside the folded branch: its top tab takes over.
                if prev != t {
                    if let Some(v) = w.tabs.get(&prev).and_then(|s| s.view.clone()) {
                        v.set_visible(false);
                    }
                    app.activate_tab(window, t);
                }
            }
            app.session_dirty = true;
            ok()
        }
        Command::CloseBranch { id } => {
            let root = tab_id(id);
            let mut branch: Vec<TabId> = app
                .window(window)
                .map(|w| w.strip.tabs().iter().filter(|t| w.strip.is_descendant(t.id, root)).map(|t| t.id).collect())
                .unwrap_or_default();
            branch.push(root);
            for t in branch {
                app.close_tab(window, t);
            }
            ok()
        }
        Command::PageMenuSelect { id } => {
            if let Some((_, menu, _)) = app.page_menu.take() {
                menu.select(id);
            }
            if let Some(w) = app.window_mut(window) {
                w.flyout.hide();
            }
            ok()
        }
        Command::SpaceSwitch { id } => {
            switch_space(app, window, id);
            ok()
        }
        Command::SpaceCreate { tab, name } => {
            let Some(w) = app.window_mut(window) else { return ok() };
            let name: String = name.trim().chars().take(30).collect();
            let id = w.strip.create_space(&name);
            w.state_dirty = true;
            match tab {
                // "Move to a new space": the tab goes there and you follow it.
                Some(t) => {
                    move_to_space(app, window, tab_id(t), id);
                    switch_space(app, window, id);
                }
                None => switch_space(app, window, id),
            }
            app.session_dirty = true;
            ok()
        }
        Command::SpaceUpdate { id, name, color, icon } => {
            if let Some(w) = app.window_mut(window) {
                if let Some(s) = w.strip.space_mut(id) {
                    if let Some(n) = name {
                        s.name = n.trim().chars().take(30).collect();
                    }
                    if let Some(c) = color.filter(|c| mizu_tabs::SPACE_COLORS.contains(&c.as_str())) {
                        s.color = c;
                    }
                    if let Some(i) = icon.filter(|i| mizu_tabs::SPACE_ICONS.contains(&i.as_str())) {
                        s.icon = i;
                    }
                }
                w.state_dirty = true;
            }
            app.session_dirty = true;
            ok()
        }
        Command::SpaceDelete { id } => {
            if let Some(w) = app.window_mut(window) {
                w.strip.delete_space(id);
                w.state_dirty = true;
                w.layout();
            }
            app.session_dirty = true;
            ok()
        }
        Command::TabToSpace { tab, space } => {
            move_to_space(app, window, tab_id(tab), space);
            app.session_dirty = true;
            ok()
        }
        Command::GroupCreate { tab } => {
            if let Some(w) = app.window_mut(window) {
                if let Some(g) = w.strip.create_group(tab_id(tab), "") {
                    w.state_dirty = true;
                    // Ask for a name right away, next to the new group's chip.
                    let _ = g;
                }
            }
            app.session_dirty = true;
            ok()
        }
        Command::GroupSet { tab, group } => {
            if let Some(w) = app.window_mut(window) {
                w.strip.set_group(tab_id(tab), group);
                w.state_dirty = true;
            }
            app.session_dirty = true;
            ok()
        }
        Command::GroupUpdate { id, name, color, collapsed } => {
            if let Some(w) = app.window_mut(window) {
                let active_in_group = w.active_tab().and_then(|t| w.strip.get(t)).is_some_and(|t| t.group == Some(id));
                if let Some(g) = w.strip.group_mut(id) {
                    if let Some(n) = name {
                        g.name = n.trim().chars().take(40).collect();
                    }
                    if let Some(c) = color.filter(|c| mizu_tabs::GROUP_COLORS.contains(&c.as_str())) {
                        g.color = c;
                    }
                    if let Some(c) = collapsed {
                        g.collapsed = c;
                    }
                }
                // Collapsing the group of the active tab moves on to a tab outside it.
                if collapsed == Some(true) && active_in_group {
                    let space = w.strip.active_space();
                    let next = w.strip.tabs().iter().find(|t| t.group != Some(id) && t.space == space).map(|t| t.id);
                    if let Some(next) = next {
                        app.activate_tab(window, next);
                    }
                }
                if let Some(w) = app.window_mut(window) {
                    w.state_dirty = true;
                }
            }
            app.session_dirty = true;
            ok()
        }
        Command::GroupUngroup { id } => {
            if let Some(w) = app.window_mut(window) {
                w.strip.ungroup(id);
                w.state_dirty = true;
            }
            app.session_dirty = true;
            ok()
        }
        Command::GroupClose { id } => {
            let tabs = app.window(window).map(|w| w.strip.group_tabs(id)).unwrap_or_default();
            for t in tabs {
                app.close_tab(window, t);
            }
            ok()
        }
        Command::Find { text, case_sensitive } => {
            let posted = app.window(window).map(|w| (w.id, w.active_view()));
            if let Some((wid, Some(v))) = posted {
                if text.is_empty() {
                    v.find_stop();
                    post_find_result(wid, 0, 0);
                } else {
                    v.find_start(&text, case_sensitive, move |active, count| post_find_result(wid, active, count));
                }
            }
            ok()
        }
        Command::FindNext { forward } => {
            with_active_view(app, window, |_, v| v.find_next(forward));
            ok()
        }
        Command::FindClose => {
            with_active_view(app, window, |_, v| {
                v.find_stop();
                v.focus();
            });
            ok()
        }
        Command::ActivateTab { id } => {
            app.activate_tab(window, tab_id(id));
            app.show_next_prompt(window);
            ok()
        }
        Command::MoveTab { id, index } => {
            if let Some(w) = app.window_mut(window) {
                w.strip.move_tab(tab_id(id), index);
                w.state_dirty = true;
            }
            app.session_dirty = true;
            ok()
        }
        Command::PinTab { id, pinned } => {
            if let Some(w) = app.window_mut(window) {
                w.strip.set_pinned(tab_id(id), pinned);
                w.state_dirty = true;
            }
            app.session_dirty = true;
            ok()
        }
        Command::PinnedHome { id, reset } => {
            let tab = tab_id(id);
            let home = app.window_mut(window).and_then(|w| {
                let t = w.strip.get_mut(tab)?;
                if reset {
                    t.pinned_url = Some(t.url.clone());
                    w.state_dirty = true;
                    None
                } else {
                    t.pinned_url.clone()
                }
            });
            if let Some(url) = home {
                app.activate_tab(window, tab);
                app.navigate_active(window, &url);
            }
            app.session_dirty = true;
            ok()
        }
        Command::DiscardTab { id, others } => {
            let targets: Vec<TabId> = match app.window(window) {
                Some(w) if others => w
                    .tabs
                    .iter()
                    .filter(|(t, s)| t.0 != id && !s.audible && s.view.is_some())
                    .map(|(t, _)| *t)
                    .collect(),
                Some(_) => vec![tab_id(id)],
                None => Vec::new(),
            };
            for t in targets {
                app.discard_tab(window, t);
            }
            ok()
        }
        Command::MuteTab { id, muted } => {
            if let Some(v) = app.window(window).and_then(|w| w.tabs.get(&tab_id(id))).and_then(|t| t.view.clone()) {
                v.set_muted(muted);
            }
            ok()
        }
        Command::DuplicateTab { id } => {
            let url = app.window(window).and_then(|w| w.strip.get(tab_id(id))).map(|t| t.url.clone());
            if let Some(url) = url {
                app.open_tab(window, url, OpenOptions { activate: true, popup: false, load_now: true, adjacent: true, parent: None });
            }
            ok()
        }
        Command::ReloadTab { id } => {
            reload_tab(app, window, tab_id(id), false);
            ok()
        }
        Command::CloseOtherTabs { id } => {
            let others: Vec<TabId> = app
                .window(window)
                .map(|w| w.strip.space_tabs().iter().filter(|t| t.id.0 != id && !t.pinned).map(|t| t.id).collect())
                .unwrap_or_default();
            for t in others {
                app.close_tab(window, t);
            }
            ok()
        }
        Command::CloseTabsRight { id } => {
            let right: Vec<TabId> = app
                .window(window)
                .map(|w| {
                    let tabs = w.strip.space_tabs();
                    let pos = tabs.iter().position(|t| t.id.0 == id).unwrap_or(tabs.len());
                    tabs.iter().skip(pos + 1).map(|t| t.id).collect()
                })
                .unwrap_or_default();
            for t in right {
                app.close_tab(window, t);
            }
            ok()
        }
        Command::ReopenClosedTab => {
            app.reopen_closed_tab(window);
            ok()
        }

        // ── Navigation ───────────────────────────────────────────
        Command::Navigate { input } => {
            // "/mute" and Enter before the suggestions arrived.
            if let Some(cmd) = crate::quick::query(&input).filter(|q| !q.is_empty()).and_then(|q| crate::quick::find(&app.settings, q).into_iter().next()) {
                commit(app, window, key, &cmd.url);
                return ok();
            }
            if let Some(url) = crate::omnibox::resolve_input(&app.settings, &input) {
                app.navigate_active(window, &url);
            }
            ok()
        }
        Command::OpenUrl { url, disposition } => {
            open_url(app, window, url, disposition);
            ok()
        }
        Command::Back => {
            with_active_view(app, window, |key, v| {
                hot::allow_internal(key);
                v.go_back();
            });
            ok()
        }
        Command::Forward => {
            with_active_view(app, window, |key, v| {
                hot::allow_internal(key);
                v.go_forward();
            });
            ok()
        }
        Command::Reload { bypass_cache } => {
            if let Some(t) = active_tab(app, window) {
                reload_tab(app, window, t, bypass_cache);
            }
            ok()
        }
        Command::Stop => {
            with_active_view(app, window, |_, v| v.stop());
            ok()
        }
        Command::Home => {
            let home = app.settings.general.home_page.clone();
            app.navigate_active(window, &home);
            ok()
        }
        Command::OmniboxInput { text } => {
            let private = app.window(window).is_some_and(|w| w.private);
            let items = crate::omnibox::suggest(&app.settings, app.storage_for(private), &text, &open_tabs(app, window));
            let anchor = app.window(window).map(|w| w.omnibox_anchor).unwrap_or_default();
            let wants_remote = app.settings.search.remote_suggestions
                && !private
                && items.first().is_some_and(|s| s.kind == "search");
            let data = json!({ "items": items, "selected": 0, "width": anchor.width });
            let preconnect = app.settings.performance.preconnect;
            let search_origin = mizu_core::omnibox::origin_of(&app.settings.search.active_engine().template);
            if let Some(w) = app.window_mut(window) {
                if preconnect {
                    // Enter goes to the first suggestion: open the connection now.
                    let target = items.first().and_then(|s| match s.kind {
                        "navigate" | "history" | "bookmark" => mizu_core::omnibox::origin_of(&s.url),
                        "search" => search_origin.clone(),
                        _ => None,
                    });
                    if let Some(origin) = target.filter(|o| o.starts_with("https://") || o.starts_with("http://")) {
                        preconnect_origin(w, &origin);
                    }
                }
                w.suggestions = items;
                w.omnibox_query = text.clone();
                w.post_chrome(&Event::Suggestions { items: data["items"].clone() }.to_json());
            }
            if wants_remote {
                if let Some(template) = mizu_settings::suggest_template(&app.settings.search.active_engine().id) {
                    crate::omnibox::fetch_remote(window, text.trim(), template, app.worker.clone());
                }
            }
            if data["items"].as_array().is_some_and(|a| !a.is_empty()) {
                app.show_flyout(window, FlyoutKind::Omnibox, anchor, data, None);
            } else if let Some(w) = app.window_mut(window) {
                if w.flyout.is_open(FlyoutKind::Omnibox) {
                    w.flyout.hide();
                }
            }
            ok()
        }
        Command::OmniboxHighlight { index } => {
            if let Some(w) = app.window(window) {
                if w.flyout.is_open(FlyoutKind::Omnibox) {
                    if let Some(v) = &w.flyout.view {
                        let ev = Event::Flyout {
                            kind: FlyoutKind::Omnibox,
                            data: json!({ "items": w.suggestions, "selected": index, "width": w.omnibox_anchor.width }),
                        };
                        v.post_json(&ev.to_json());
                    }
                }
            }
            ok()
        }
        Command::OmniboxCommit { index } => {
            let url = app.window(window).and_then(|w| w.suggestions.get(index)).map(|s| s.url.clone());
            if let Some(w) = app.window_mut(window) {
                w.flyout.hide();
                w.suggestions.clear();
            }
            if let Some(url) = url {
                commit(app, window, key, &url);
            }
            ok()
        }
        Command::OmniboxClose => {
            if let Some(w) = app.window_mut(window) {
                if w.flyout.is_open(FlyoutKind::Omnibox) {
                    w.flyout.hide();
                }
            }
            ok()
        }
        Command::Zoom { delta } => {
            zoom(app, window, delta);
            ok()
        }
        Command::Print => {
            with_active_view(app, window, |_, v| v.print());
            ok()
        }
        Command::Devtools => {
            if app.settings.advanced.developer_tools {
                with_active_view(app, window, |_, v| v.open_devtools());
            }
            ok()
        }
        Command::TaskManager => {
            with_active_view(app, window, |_, v| v.open_task_manager());
            ok()
        }
        Command::ToggleBookmark => {
            toggle_bookmark(app, window);
            ok()
        }

        // ── Prompts & panels ─────────────────────────────────────
        Command::PermissionResponse { prompt_id, allow, remember } => {
            app.answer_prompt(prompt_id, allow, remember);
            ok()
        }
        Command::ConfirmResponse { accepted, dont_ask_again } => {
            if let Some(w) = app.window_mut(window) {
                w.flyout.hide();
            }
            let kind = app.pending_confirm.take().filter(|(w, _)| *w == window).map(|(_, k)| k);
            if accepted {
                match kind.unwrap_or(crate::app::ConfirmKind::CloseWindow) {
                    crate::app::ConfirmKind::CloseWindow => {
                        if dont_ask_again {
                            app.settings.general.confirm_close_multiple_tabs = false;
                            app.persist_settings();
                        }
                        app.close_window(window);
                    }
                    crate::app::ConfirmKind::InstallUpdate => {
                        if let Err(e) = app.install_update() {
                            app.toast_all(&e);
                        }
                    }
                    crate::app::ConfirmKind::OpenExternal => {
                        if let Some((uri, origin, scheme, private)) = app.pending_external.take() {
                            if dont_ask_again && !private && !origin.is_empty() {
                                app.settings.privacy.external_apps.retain(|r| !(r.origin == origin && r.scheme == scheme));
                                app.settings.privacy.external_apps.push(mizu_settings::ExternalAppRule { origin, scheme });
                                app.persist_settings();
                            }
                            crate::external::launch(&uri);
                        }
                    }
                    crate::app::ConfirmKind::DownloadUpdate => {
                        app.open_tab(window, crate::update::RELEASES_URL.to_owned(), crate::tabs::OpenOptions::foreground());
                    }
                }
            }
            ok()
        }
        Command::BlockElement => {
            if let Some(w) = app.window_mut(window) {
                w.flyout.hide();
            }
            crate::picker::start(app, window);
            ok()
        }
        Command::ShieldToggleSite { enabled } => {
            let host = app.current_url(window).and_then(|u| mizu_core::omnibox::host_of(&u)).map(|h| crate::shield::normalize_host(&h));
            if let Some(host) = host {
                app.settings.privacy.allowlist.retain(|h| crate::shield::normalize_host(h) != host);
                if !enabled {
                    app.settings.privacy.allowlist.push(host);
                }
                app.persist_settings();
                app.apply_settings_to_surfaces();
                if let Some(t) = active_tab(app, window) {
                    reload_tab(app, window, t, false);
                }
            }
            ok()
        }
        Command::DownloadAction { id, action } => {
            crate::internal::download_action(app, window, id, action);
            ok()
        }
        Command::MediaControl { tab, action, value } => {
            let Some(key) = app.media_key_for_tab(tab) else { return ok() };
            match action.as_str() {
                "volume" => app.set_media_volume(key, value.unwrap_or(1.0)),
                "focus" => {
                    if let Some(hot::Role::Tab { window: w, tab: t }) = hot::role(key) {
                        app.activate_tab(w, t);
                        if w != window {
                            if let Some(win) = app.window(w) {
                                crate::win::bring_to_front(win.hwnd);
                            }
                        }
                    }
                }
                "toggle" | "play" | "pause" | "next" | "prev" => crate::media::control(key, &action, None),
                _ => {}
            }
            ok()
        }
        Command::CrashReports => {
            let dir = mizu_core::paths::crashes_dir();
            let count = std::fs::read_dir(&dir).map(|r| r.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "txt")).count()).unwrap_or(0);
            Ok(Some(json!({ "count": count })))
        }
        Command::OpenCrashFolder => {
            let dir = mizu_core::paths::crashes_dir();
            let _ = std::fs::create_dir_all(&dir);
            crate::win::shell_open(&dir.to_string_lossy());
            ok()
        }
        Command::SystemFonts => Ok(Some(serde_json::to_value(crate::win::font_families()).unwrap_or_default())),
        Command::DownloadsOpenFolder => {
            let dir = &app.settings.downloads.directory;
            let dir = if dir.trim().is_empty() { crate::downloads::default_dir() } else { std::path::PathBuf::from(dir) };
            crate::win::shell_open(&dir.to_string_lossy());
            ok()
        }
        Command::DownloadsClear => {
            let storage = Some(&app.storage);
            app.downloads.clear_finished(storage);
            ok()
        }
        other => crate::internal::handle_data(app, window, key, other),
    }
}
