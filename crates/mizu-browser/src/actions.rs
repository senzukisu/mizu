//! Browser actions shared by the toolbar, menus and keyboard shortcuts.

use crate::app::App;
use crate::hot;
use crate::queue;
use crate::shortcuts::Shortcut;
use crate::tabs::OpenOptions;
use mizu_core::ids::{TabId, WindowId};
use mizu_core::internal::{InternalPage, is_internal_url};
use mizu_engine::ViewKey;
use mizu_ui::protocol::{Disposition, FlyoutKind};
use mizu_ui::Event;
use serde_json::{Value, json};
use crate::commands::active_tab;

/// Tabs the search box can switch to: every other tab of windows of the same kind.
pub fn open_tabs(app: &App, window: WindowId) -> Vec<crate::omnibox::OpenTab> {
    let private = app.window(window).is_some_and(|w| w.private);
    let current = app.window(window).and_then(|w| w.active_tab());
    app.windows
        .iter()
        .filter(|w| w.private == private && !w.closing)
        .flat_map(|w| w.strip.tabs().iter().map(move |t| (w.id, t)))
        .filter(|(_, t)| Some(t.id) != current && !t.url.starts_with("mizu://newtab"))
        .map(|(w, t)| (w.0, t.id.0, t.title.clone(), t.url.clone()))
        .collect()
}

/// Does what a suggestion stands for: runs a command, copies an answer, switches to a tab or
/// opens an address.
pub fn commit(app: &mut App, window: WindowId, key: ViewKey, url: &str) {
    if let Some(cmd) = url.strip_prefix("mizu-cmd:") {
        if let Some(w) = app.window(window) {
            w.post_chrome(&Event::FocusContent.to_json());
        }
        crate::quick::run(app, window, key, cmd);
    } else if let Some(result) = url.strip_prefix("mizu-calc:") {
        if let Some(w) = app.window(window) {
            w.post_chrome(&Event::CopyText { text: result.to_owned() }.to_json());
        }
    } else if let Some(text) = url.strip_prefix("mizu-fill:") {
        if let Some(w) = app.window(window) {
            if let Some(c) = &w.chrome {
                c.focus();
            }
            w.post_chrome(&Event::FillAddress { text: text.to_owned() }.to_json());
        }
    } else if let Some(target) = url.strip_prefix("mizu-tab:") {
        let ids = target.split_once(':').and_then(|(w, t)| Some((w.parse::<u64>().ok()?, t.parse::<u64>().ok()?)));
        // Only tabs this window may see (never private ones from a normal window).
        let Some((w, t)) = ids.filter(|(w, t)| open_tabs(app, window).iter().any(|o| o.0 == *w && o.1 == *t)) else { return };
        let wid = WindowId(w);
        app.activate_tab(wid, TabId(t));
        if wid != window {
            if let Some(win) = app.window(wid) {
                crate::win::bring_to_front(win.hwnd);
            }
        }
    } else {
        app.navigate_active(window, url);
    }
}

/// Sends a find result to the window's chrome (runs from engine callbacks).
pub fn post_find_result(window: WindowId, active: i32, count: i32) {
    queue::with_app(move |a| {
        if let Some(w) = a.window(window) {
            w.post_chrome(&Event::FindResult { active, count }.to_json());
        }
    });
}

pub fn with_active_view(app: &App, window: WindowId, f: impl FnOnce(ViewKey, &mizu_engine::View)) {
    if let Some(w) = app.window(window) {
        if let Some(t) = w.active_tab() {
            if let Some(v) = w.tabs.get(&t).and_then(|s| s.view.as_ref()) {
                f(t.0, v);
            }
        }
    }
}

pub fn reload_tab(app: &mut App, window: WindowId, tab: TabId, bypass: bool) {
    let Some(w) = app.window_mut(window) else { return };
    let url = w.strip.get(tab).map(|t| t.url.clone()).unwrap_or_default();
    let Some(state) = w.tabs.get_mut(&tab) else { return };
    match &state.view {
        Some(v) if state.crashed => {
            state.crashed = false;
            crate::tabs::load(tab.0, v, &url);
        }
        Some(v) => {
            if is_internal_url(&url) {
                hot::allow_internal(tab.0);
            }
            v.reload(bypass);
        }
        None => {
            state.pending_url = Some(url);
            app.ensure_view(window, tab);
        }
    }
}

pub fn zoom(app: &mut App, window: WindowId, delta: i32) {
    const STEPS: [f64; 13] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
    // Reset goes back to the default zoom from Settings, not to 100%.
    let default = f64::from(app.settings.appearance.zoom_percent) / 100.0;
    with_active_view(app, window, |_, v| {
        let current = v.zoom();
        let next = match delta.signum() {
            0 => default,
            1 => STEPS.iter().copied().find(|s| *s > current + 0.001).unwrap_or(3.0),
            _ => STEPS.iter().rev().copied().find(|s| *s < current - 0.001).unwrap_or(0.25),
        };
        v.set_zoom(next);
    });
}

pub fn toggle_bookmark(app: &mut App, window: WindowId) {
    let Some(w) = app.window(window) else { return };
    if w.private {
        return;
    }
    let Some(tab) = w.active_tab() else { return };
    let Some(t) = w.strip.get(tab) else { return };
    let (url, title) = (t.url.clone(), t.title.clone());
    if url.is_empty() || url.starts_with("mizu://newtab") {
        return;
    }
    let existing = app.storage.find_bookmark_by_url(&url).ok().flatten();
    if existing.is_none() {
        let title = if title.is_empty() { url.clone() } else { title };
        // The remembered folder may have been deleted since; fall back to "Other bookmarks".
        let folder = app.last_bookmark_folder;
        if app.storage.add_bookmark(folder, &title, &url).is_err() {
            app.last_bookmark_folder = mizu_storage::OTHER_BOOKMARKS_ID;
            let _ = app.storage.add_bookmark(mizu_storage::OTHER_BOOKMARKS_ID, &title, &url);
        }
    }
    app.bookmarks_bar = None;
    if let Some(w) = app.window_mut(window) {
        w.state_dirty = true;
    }
    for w in &mut app.windows {
        w.state_dirty = true;
    }
}

pub fn open_url(app: &mut App, window: WindowId, url: String, disposition: Disposition) {
    let Some(url) = crate::omnibox::resolve_input(&app.settings, &url) else { return };
    // App windows (the welcome tour) show one page: everything else goes to the browser.
    if app.window(window).is_some_and(|w| w.app) {
        let target = match app.main_window(false) {
            Some(w) => w,
            None => app.new_window(false, Some(Vec::new())),
        };
        app.open_tab(target, url, OpenOptions::foreground());
        if let Some(w) = app.window(target) {
            crate::win::bring_to_front(w.hwnd);
        }
        return;
    }
    match disposition {
        Disposition::Current => app.navigate_active(window, &url),
        Disposition::NewTab => {
            app.open_tab(window, url, OpenOptions { activate: true, popup: false, load_now: true, adjacent: true, parent: None });
        }
        Disposition::Background => {
            app.open_tab(window, url, OpenOptions::background());
        }
        Disposition::NewWindow => {
            // A link from a private window stays private.
            let private = app.window(window).is_some_and(|w| w.private);
            app.new_window(private, Some(vec![url]));
        }
        Disposition::PrivateWindow => {
            app.new_window(true, Some(vec![url]));
        }
    }
}

pub fn focus_omnibox(app: &App, window: WindowId) {
    if let Some(w) = app.window(window) {
        if let Some(c) = &w.chrome {
            c.focus();
        }
        w.post_chrome(&Event::FocusOmnibox.to_json());
    }
}

pub fn open_internal(app: &mut App, window: WindowId, page: InternalPage) {
    // Reuse an existing tab showing the page.
    let existing = app.window(window).and_then(|w| {
        w.strip.tabs().iter().find(|t| InternalPage::from_url(&t.url) == Some(page)).map(|t| t.id)
    });
    match existing {
        Some(t) => app.activate_tab(window, t),
        None => {
            let reuse_newtab = app.current_url(window).is_some_and(|u| u.starts_with("mizu://newtab"));
            if reuse_newtab {
                app.navigate_active(window, &page.url());
            } else {
                app.open_tab(window, page.url(), OpenOptions { activate: true, popup: false, load_now: true, adjacent: true, parent: None });
            }
        }
    }
}

pub fn run_shortcut(app: &mut App, window: WindowId, s: Shortcut) {
    // App windows (the welcome tour) have no tabs or toolbar: only zoom, Esc and full screen.
    if app.window(window).is_some_and(|w| w.app)
        && !matches!(s, Shortcut::ZoomIn | Shortcut::ZoomOut | Shortcut::ZoomReset | Shortcut::Escape | Shortcut::Fullscreen)
    {
        return;
    }
    match s {
        Shortcut::NewTab => {
            app.open_tab(window, InternalPage::NewTab.url(), OpenOptions::foreground());
            focus_omnibox(app, window);
        }
        Shortcut::NewWindow => {
            app.new_window(false, None);
        }
        Shortcut::NewPrivateWindow => {
            app.new_window(true, None);
        }
        Shortcut::CloseTab => {
            if let Some(t) = active_tab(app, window) {
                app.close_tab(window, t);
            }
        }
        Shortcut::ReopenClosedTab => app.reopen_closed_tab(window),
        Shortcut::NextTab | Shortcut::PrevTab => {
            let next = app.window(window).and_then(|w| w.strip.cycle(s == Shortcut::NextTab));
            if let Some(t) = next {
                app.activate_tab(window, t);
            }
        }
        Shortcut::SelectTab(n) => {
            let t = app.window(window).and_then(|w| w.strip.by_shortcut(n));
            if let Some(t) = t {
                app.activate_tab(window, t);
            }
        }
        Shortcut::FocusOmnibox => focus_omnibox(app, window),
        Shortcut::Reload | Shortcut::HardReload => {
            if let Some(t) = active_tab(app, window) {
                reload_tab(app, window, t, s == Shortcut::HardReload);
            }
        }
        Shortcut::Back => with_active_view(app, window, |key, v| {
            hot::allow_internal(key);
            v.go_back();
        }),
        Shortcut::Forward => with_active_view(app, window, |key, v| {
            hot::allow_internal(key);
            v.go_forward();
        }),
        Shortcut::Home => {
            let home = app.settings.general.home_page.clone();
            app.navigate_active(window, &home);
        }
        Shortcut::BookmarkPage => toggle_bookmark(app, window),
        Shortcut::ToggleBookmarksBar => {
            app.settings.appearance.show_bookmarks_bar = !app.settings.appearance.show_bookmarks_bar;
            app.persist_settings();
            app.apply_settings_to_surfaces();
        }
        Shortcut::History => open_internal(app, window, InternalPage::History),
        Shortcut::Downloads => open_internal(app, window, InternalPage::Downloads),
        Shortcut::Bookmarks => open_internal(app, window, InternalPage::Bookmarks),
        Shortcut::ClearData => {
            let url = "mizu://settings/#privacy".to_owned();
            app.open_tab(window, url, OpenOptions::foreground());
        }
        Shortcut::Fullscreen => {
            if let Some(w) = app.window_mut(window) {
                if w.fullscreen.element {
                    w.set_fullscreen(Some(false), Some(false));
                } else {
                    let on = !w.fullscreen.browser;
                    w.set_fullscreen(Some(on), None);
                }
            }
        }
        Shortcut::Escape => {
            if let Some(w) = app.window_mut(window) {
                w.flyout.hide();
            }
            queue::with_app(move |a| {
                if let Some(v) = a.window(window).and_then(|w| w.active_view()) {
                    v.focus();
                }
            });
        }
        Shortcut::ZoomIn => zoom(app, window, 1),
        Shortcut::ZoomOut => zoom(app, window, -1),
        Shortcut::ZoomReset => zoom(app, window, 0),
        Shortcut::MediaToggle | Shortcut::MediaNext | Shortcut::MediaPrev => {
            let private = app.window(window).is_some_and(|w| w.private);
            if let Some(key) = app.media_current(private) {
                let cmd = match s {
                    Shortcut::MediaNext => "next",
                    Shortcut::MediaPrev => "prev",
                    _ => "toggle",
                };
                crate::media::control(key, cmd, None);
            }
        }
        Shortcut::Find | Shortcut::FindNext | Shortcut::FindPrev => {
            let step = match s {
                Shortcut::FindNext => Some(true),
                Shortcut::FindPrev => Some(false),
                _ => None,
            };
            if let Some(w) = app.window(window) {
                if let Some(c) = &w.chrome {
                    c.focus();
                }
                w.post_chrome(&Event::FindShow { step }.to_json());
            }
        }
    }
}

/// Shows another space: its last active tab, or a new tab when it has none.
pub fn switch_space(app: &mut App, window: WindowId, id: u32) {
    let Some(w) = app.window_mut(window) else { return };
    if w.strip.active_space() == id && w.active_tab().and_then(|t| w.strip.get(t)).is_some_and(|t| t.space == id) {
        return;
    }
    let target = w.strip.space_last_tab(id);
    if !w.strip.set_active_space(id) {
        return;
    }
    w.state_dirty = true;
    match target {
        Some(t) => app.activate_tab(window, t),
        None => {
            app.open_tab(window, InternalPage::NewTab.url(), OpenOptions::foreground());
        }
    }
    app.session_dirty = true;
}

/// Moves a tab to another space. When it was the tab on screen, the current space's previous
/// tab takes its place (or a new tab, if the space is now empty).
pub fn move_to_space(app: &mut App, window: WindowId, tab: TabId, space: u32) {
    let Some(w) = app.window_mut(window) else { return };
    let was_active = w.active_tab() == Some(tab);
    if w.split.is_some_and(|s| s.left == tab || s.right == tab) {
        w.split = None;
    }
    let next = w.strip.move_to_space(tab, space);
    w.state_dirty = true;
    if !was_active {
        return;
    }
    match next {
        Some(n) => {
            if let Some(v) = w.tabs.get(&tab).and_then(|s| s.view.clone()) {
                v.set_visible(false);
            }
            // The strip already points at `n`; show its view.
            app.activate_tab(window, n);
        }
        None => {
            app.open_tab(window, InternalPage::NewTab.url(), OpenOptions::foreground());
        }
    }
    if let Some(w) = app.window(window) {
        w.layout();
    }
}

/// Opens a connection (DNS, TCP, TLS) to `origin` from the window's hidden spare view, so the
/// page starts sooner when the address is entered. Each origin once per window (recently).
pub fn preconnect_origin(w: &mut crate::window::BrowserWindow, origin: &str) {
    if w.preconnected.iter().any(|o| o == origin) {
        return;
    }
    let Some(spare) = &w.spare else { return };
    let Ok(href) = serde_json::to_string(origin) else { return };
    spare.execute_script(&format!(
        "(()=>{{const d=document;const add=(r)=>{{const l=d.createElement('link');l.rel=r;l.href={href};(d.head||d.documentElement||d).appendChild(l);}};add('dns-prefetch');add('preconnect');}})()"
    ));
    w.preconnected.push(origin.to_owned());
    if w.preconnected.len() > 16 {
        w.preconnected.remove(0);
    }
}

pub fn page_menu_json(items: &[mizu_engine::PageMenuItem]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|i| {
                json!({
                    "id": i.id,
                    "label": i.label,
                    "name": i.name,
                    "kind": match i.kind {
                        mizu_engine::PageMenuKind::Command => "command",
                        mizu_engine::PageMenuKind::Check => "check",
                        mizu_engine::PageMenuKind::Radio => "radio",
                        mizu_engine::PageMenuKind::Separator => "separator",
                        mizu_engine::PageMenuKind::Submenu => "submenu",
                    },
                    "checked": i.checked,
                    "enabled": i.enabled,
                    "shortcut": i.shortcut,
                    "children": page_menu_json(&i.children),
                })
            })
            .collect(),
    )
}

impl App {
    /// Shows a page's context menu in Mizu's style at the point it was requested.
    pub fn show_page_menu(&mut self, window: WindowId, tab: TabId, x: i32, y: i32, items: &[mizu_engine::PageMenuItem], menu: mizu_engine::PageMenu) {
        let Some(w) = self.window(window) else { return };
        let rect = w.tab_rect(tab);
        let scale = crate::win::dpi_scale(w.hwnd);
        let anchor = mizu_ui::protocol::Anchor {
            x: f64::from(rect.left + x) / scale,
            y: f64::from(rect.top + y) / scale,
            width: 1.0,
            height: 1.0,
        };
        let data = json!({ "items": page_menu_json(items) });
        self.page_menu = Some((window, menu, std::time::Instant::now()));
        self.show_flyout(window, FlyoutKind::PageMenu, anchor, data, None);
    }
}
