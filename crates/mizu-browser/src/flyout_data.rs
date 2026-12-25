//! What each flyout panel shows, gathered when it opens.

use crate::app::App;
use crate::commands::active_tab;
use crate::hot;
use mizu_core::ids::{TabId, WindowId};
use mizu_ui::protocol::FlyoutKind;
use serde_json::{Value, json};

pub fn flyout_data(app: &App, window: WindowId, kind: FlyoutKind, tab_id: Option<u64>) -> Value {
    let private = app.window(window).is_some_and(|w| w.private);
    match kind {
        FlyoutKind::Downloads => app.downloads.to_json(private),
        // Its data comes with the request (App::show_page_menu).
        FlyoutKind::PageMenu => Value::Null,
        FlyoutKind::GroupMenu => {
            let g = tab_id.and_then(|id| app.window(window)?.strip.group(id as u32).cloned());
            let count = tab_id.map(|id| app.window(window).map(|w| w.strip.group_tabs(id as u32).len()).unwrap_or(0)).unwrap_or(0);
            json!({ "group": g, "count": count, "colors": mizu_tabs::GROUP_COLORS })
        }
        FlyoutKind::Media => json!({ "items": app.media.to_json(private), "pause_others": app.settings.media.pause_others }),
        FlyoutKind::SpaceMenu => {
            let Some(w) = app.window(window) else { return Value::Null };
            let spaces: Vec<Value> = w
                .strip
                .spaces()
                .iter()
                .map(|s| json!({ "id": s.id, "name": s.name, "color": s.color, "icon": s.icon, "count": w.strip.space_tab_count(s.id) }))
                .collect();
            json!({ "spaces": spaces, "active": w.strip.active_space(), "colors": mizu_tabs::SPACE_COLORS, "icons": mizu_tabs::SPACE_ICONS })
        }
        FlyoutKind::TabMenu => {
            let tab = tab_id.and_then(|id| app.window(window)?.strip.get(TabId(id)).cloned());
            let state = tab_id.and_then(|id| app.window(window)?.tabs.get(&TabId(id)));
            let count = app.window(window).map(|w| w.strip.space_tabs().len()).unwrap_or(0);
            json!({
                "id": tab_id,
                "pinned": tab.as_ref().is_some_and(|t| t.pinned),
                "group": tab.as_ref().and_then(|t| t.group),
                "split": app.window(window).and_then(|w| w.split).map(|s| json!([s.left.0, s.right.0])),
                "groups": app.window(window).map(|w| {
                    let space = w.strip.active_space();
                    w.strip.groups().iter().filter(|g| w.strip.tabs().iter().any(|t| t.group == Some(g.id) && t.space == space)).cloned().collect::<Vec<_>>()
                }).unwrap_or_default(),
                "space": tab.as_ref().map(|t| t.space),
                "kids": app.window(window).map_or(0, |w| w.strip.children_count(TabId(tab_id.unwrap_or_default()))),
                "spaces": app.window(window).map(|w| w.strip.spaces().to_vec()).unwrap_or_default(),
                "away": tab.as_ref().is_some_and(mizu_tabs::Tab::away_from_pin),
                "home": tab.as_ref().and_then(|t| t.pinned_url.clone()),
                "muted": state.is_some_and(|s| s.muted),
                "count": count,
                "closed": app.window(window).map(|w| w.strip.closed_tabs().count()).unwrap_or(0),
                "active": app.window(window).and_then(|w| w.strip.active()).map(|t| t.0) == tab_id,
                "unloaded": state.is_none_or(|s| s.view.is_none()),
                "others": app.window(window).map_or(0, |w| w.tabs.iter().filter(|(t, s)| Some(t.0) != tab_id && s.view.is_some() && !s.audible).count()),
            })
        }
        FlyoutKind::BookmarkMenu => {
            let b = tab_id.and_then(|id| app.storage.bookmark(id as i64).ok());
            match b {
                Some(b) => json!({
                    "id": b.id,
                    "title": b.title,
                    "url": b.url,
                    "folder": b.kind == mizu_storage::BookmarkKind::Folder,
                    "private": private,
                }),
                None => Value::Null,
            }
        }
        FlyoutKind::Shield | FlyoutKind::SiteInfo => {
            let url = app.current_url(window).unwrap_or_default();
            let key = active_tab(app, window).map(|t| t.0).unwrap_or_default();
            let (blocked, hosts, allowlisted, fp) = hot::with(|h| {
                (
                    h.page_blocked.get(&key).map_or(0, |p| p.total),
                    h.page_blocked.get(&key).map(hot::PageBlocked::to_json).unwrap_or_else(|| json!([])),
                    crate::shield::allowlisted(&h.allowlist, &url),
                    h.fp_report.get(&key).map(crate::scripts::FpReport::to_json).unwrap_or_else(|| json!([])),
                )
            })
            .unwrap_or_default();
            let host = mizu_core::omnibox::host_of(&url).unwrap_or_default();
            let fp_excepted = app.settings.privacy.fingerprint_exceptions.iter().any(|h| crate::https::site(h) == crate::https::site(&host));
            let origin = mizu_core::omnibox::origin_of(&url).unwrap_or_default();
            let permissions: Vec<Value> = if private {
                Vec::new()
            } else {
                app.storage
                    .all_permissions()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|p| p.origin == origin)
                    .map(|p| json!({ "kind": p.kind, "state": p.state }))
                    .collect()
            };
            json!({
                "url": url,
                "host": mizu_core::omnibox::host_of(&url).unwrap_or_default(),
                "origin": origin,
                "secure": url.starts_with("https://"),
                "blocked": blocked,
                "enabled": app.settings.privacy.content_blocking && !allowlisted,
                "global": app.settings.privacy.content_blocking,
                "tracking_prevention": app.settings.privacy.tracking_prevention,
                "hosts": hosts,
                "permissions": permissions,
                "private": private,
                "fp_level": if fp_excepted { "off" } else { app.settings.privacy.fingerprinting.as_str() },
                "fp_excepted": fp_excepted,
                "fp": fp,
            })
        }
        FlyoutKind::Bookmark => {
            let url = app.current_url(window).unwrap_or_default();
            let bm = app.storage.find_bookmark_by_url(&url).ok().flatten();
            let folders: Vec<Value> = app
                .storage
                .all_bookmarks()
                .unwrap_or_default()
                .into_iter()
                .filter(|b| b.kind == mizu_storage::BookmarkKind::Folder)
                .map(|b| json!({ "id": b.id, "title": b.title, "parent": b.parent_id }))
                .collect();
            json!({ "bookmark": bm, "folders": folders })
        }
        FlyoutKind::Menu => {
            let zoom = app.window(window).and_then(|w| w.active_tab().and_then(|t| w.tabs.get(&t))).map(|t| t.zoom).unwrap_or(1.0);
            json!({
                "private": private,
                "zoom": (zoom * 100.0).round(),
                "zoom_default": app.settings.appearance.zoom_percent,
                "fullscreen": app.window(window).is_some_and(|w| w.fullscreen.browser),
                "devtools": app.settings.advanced.developer_tools,
                "bookmarks_bar": app.settings.appearance.show_bookmarks_bar,
            })
        }
        FlyoutKind::Logins => crate::passwords::logins_flyout_data(app, window),
        FlyoutKind::Omnibox | FlyoutKind::Permission | FlyoutKind::Confirm | FlyoutKind::SavePassword => Value::Null,
    }
}
