//! Quick commands: `/dark`, `/mute`, `> clear cookies` in the address bar and the new tab's
//! search box. The table says how each one is found and drawn; [`run`] does the work.

use crate::actions::{open_internal, reload_tab, run_shortcut};
use crate::app::App;
use crate::commands::{Surface, handle};
use crate::hot;
use crate::omnibox::Suggestion;
use crate::shortcuts::Shortcut;
use crate::tabs::OpenOptions;
use mizu_core::ids::WindowId;
use mizu_core::internal::{InternalPage, is_internal_url};
use mizu_engine::ViewKey;
use mizu_settings::{Settings, Theme};
use mizu_ui::Event;
use mizu_ui::protocol::Command;

struct Quick {
    /// What is typed after "/".
    name: &'static str,
    title: &'static str,
    /// More words it is found by, incl. Russian.
    words: &'static str,
    icon: &'static str,
    /// Id in [`crate::shortcuts::ACTIONS`] when a key does the same.
    action: &'static str,
}

const fn q(name: &'static str, icon: &'static str, title: &'static str, words: &'static str, action: &'static str) -> Quick {
    Quick { name, title, words, icon, action }
}

/// In the order a bare "/" lists them: the most useful first.
const COMMANDS: &[Quick] = &[
    q("dark", "moon", "Dark theme", "тёмная темная тема ночь night theme", ""),
    q("light", "sun", "Light theme", "светлая тема день day theme", ""),
    q("darksite", "contrast", "Dark version of this site", "тёмный темный сайт страница затемнить ночь night page", ""),
    q("mute", "mute", "Mute all tabs", "звук выключить заглушить все тихо sound silence", ""),
    q("shield", "shield-check", "Turn Shield on or off for this site", "щит блокировка реклама сайт выключить включить ads", ""),
    q("block", "eye-off", "Block an element on this page", "заблокировать скрыть элемент баннер рекламу hide zap picker", ""),
    q("clean", "cookie", "Clear cookies and data for this site", "очистить куки данные сайт cookies выйти storage", ""),
    q("copy", "copy", "Copy a clean link to this page", "скопировать ссылку адрес чистую без слежки url link share", ""),
    q("private", "private", "New private window", "приватное окно инкогнито incognito", "new_private_window"),
    q("reopen", "restore", "Reopen closed tab", "вернуть восстановить закрытую вкладку undo", "reopen_tab"),
    q("shot", "image", "Save a picture of this page", "снимок скриншот картинка страницы screenshot capture", ""),
    q("split", "split", "Split the screen with a new tab", "разделить экран рядом две вкладки side", ""),
    q("sidebar", "sidebar", "Tabs on top or in the sidebar", "вкладки сбоку сверху вертикальные панель vertical", ""),
    q("find", "search", "Find on page", "найти поиск странице search", "find"),
    q("unmute", "volume", "Unmute all tabs", "звук включить все sound", ""),
    q("pause", "pause", "Play or pause music", "музыка пауза играть включить play media", "media_toggle"),
    q("next", "skip-forward", "Next track", "следующий трек песня music", "media_next"),
    q("system", "sliders", "Theme from Windows", "системная тема авто auto theme", ""),
    q("reload", "reload", "Reload without cache", "обновить перезагрузить страницу кэш refresh", "hard_reload"),
    q("bookmark", "star", "Bookmark this page", "добавить закладку сохранить save", "bookmark_page"),
    q("bar", "bookmark", "Show or hide the bookmarks bar", "панель закладок закладки", "bookmarks_bar"),
    q("pin", "pin", "Pin or unpin this tab", "закрепить открепить вкладку", ""),
    q("duplicate", "copy", "Duplicate this tab", "дублировать копия вкладку", ""),
    q("group", "folder", "Add this tab to a new group", "группа группу вкладку", ""),
    q("sleep", "drop", "Unload other tabs", "выгрузить усыпить память остальные другие memory unload", ""),
    q("only", "close", "Close other tabs", "закрыть остальные другие вкладки others", ""),
    q("print", "print", "Print this page", "печать распечатать pdf", ""),
    q("fullscreen", "fullscreen", "Full screen", "полный экран весь", "fullscreen"),
    q("zoom", "zoom-in", "Reset zoom", "сбросить масштаб обычный size", ""),
    q("site", "globe", "Settings of this site", "настройки разрешения сайта permissions", ""),
    q("window", "window", "New window", "новое окно", "new_window"),
    q("wipe", "trash", "Clear browsing data", "очистить удалить историю данные кэш cache", "clear_data"),
    q("settings", "settings", "Open settings", "настройки параметры preferences options", ""),
    q("history", "history", "Open history", "история посещения", "history"),
    q("downloads", "download", "Open downloads", "загрузки скачанные файлы", "downloads"),
    q("bookmarks", "star", "Open bookmarks", "закладки все", "bookmarks"),
    q("passwords", "key", "Open passwords", "пароли логины logins", ""),
    q("stats", "shield", "Open Mizu Shield", "щит статистика заблокировано blocked trackers", ""),
    q("scripts", "code", "Open Mizu Scripts", "скрипты userscripts", ""),
    q("fingerprint", "eye", "Check your browser fingerprint", "отпечаток проверить слежка", ""),
    q("lists", "import", "Update filter lists", "обновить списки фильтров filters", ""),
    q("import", "import", "Import from another browser", "импорт перенести chrome firefox edge", ""),
    q("new", "sparkle", "What's new in Mizu", "что нового обновление версия changes", ""),
    q("about", "info", "About Mizu", "о программе версия обновить update version", ""),
    q("welcome", "wave", "Show the welcome tour", "знакомство приветствие тур", ""),
    q("restart", "reload", "Restart Mizu", "перезапустить браузер рестарт", ""),
];

/// The text after "/" or ">" when `text` asks for commands.
pub fn query(text: &str) -> Option<&str> {
    text.trim_start().strip_prefix(['/', '>']).map(str::trim)
}

/// Writes `name.png`, or `name (2).png` when that exists: never over another file.
fn save_new(dir: &std::path::Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?;
    for n in 1..100 {
        let file = if n == 1 { format!("{name}.png") } else { format!("{name} ({n}).png") };
        match std::fs::File::create_new(dir.join(file)) {
            Ok(mut f) => return f.write_all(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// How well a command answers the lower-case query (less is better).
fn rank(c: &Quick, q: &str) -> Option<u8> {
    if q.is_empty() || c.name == q {
        return Some(0);
    }
    if c.name.starts_with(q) {
        return Some(1);
    }
    let title = c.title.to_lowercase();
    let starts = |w: &str| title.split(' ').chain(c.words.split(' ')).any(|x| x.starts_with(w));
    q.split_whitespace().all(starts).then(|| if title.starts_with(q) { 2 } else { 3 })
}

fn keys(settings: &Settings, action: &str) -> String {
    let Some(def) = crate::shortcuts::ACTIONS.iter().find(|a| a.id == action) else { return String::new() };
    match settings.shortcuts.get(action) {
        Some(own) => own.first().cloned().unwrap_or_default(),
        None => def.defaults.first().map(|s| (*s).to_owned()).unwrap_or_default(),
    }
}

fn row(settings: &Settings, c: &Quick) -> Suggestion {
    Suggestion {
        kind: "command",
        title: c.title.into(),
        display: format!("/{}", c.name),
        url: format!("mizu-cmd:{}", c.name),
        icon: c.icon,
        keys: keys(settings, c.action),
    }
}

/// Commands for the text after "/" (all of them, best first).
pub fn find(settings: &Settings, query: &str) -> Vec<Suggestion> {
    let q = query.to_lowercase();
    // "/zoom 150" sets that zoom.
    if let Some(percent) = q.strip_prefix("zoom ").and_then(zoom_percent) {
        return vec![Suggestion {
            kind: "command",
            title: format!("Zoom to {percent}%"),
            display: format!("/zoom {percent}"),
            url: format!("mizu-cmd:zoom {percent}"),
            icon: "zoom-in",
            ..Suggestion::default()
        }];
    }
    let mut found: Vec<(u8, &Quick)> = COMMANDS.iter().filter_map(|c| Some((rank(c, &q)?, c))).collect();
    found.sort_by_key(|(r, _)| *r);
    found.into_iter().map(|(_, c)| row(settings, c)).collect()
}

/// A command that plainly typed words (no "/") clearly mean, e.g. "dark theme".
pub fn guess(settings: &Settings, text: &str) -> Option<Suggestion> {
    let q = text.trim().to_lowercase();
    if q.chars().count() < 4 {
        return None;
    }
    let words = q.split_whitespace().count();
    COMMANDS
        .iter()
        .find(|c| c.title.to_lowercase().starts_with(&q) || c.name == q || (words > 1 && rank(c, &q).is_some()))
        .map(|c| row(settings, c))
}

fn zoom_percent(s: &str) -> Option<u32> {
    s.trim().trim_end_matches('%').trim().parse::<u32>().ok().filter(|p| (25..=500).contains(p))
}

fn set_theme(app: &mut App, theme: Theme) {
    app.settings.appearance.theme = theme;
    app.persist_settings();
    app.apply_settings_to_surfaces();
}

/// Runs a command by the id from its suggestion (`mizu-cmd:<id>`).
pub fn run(app: &mut App, window: WindowId, key: ViewKey, id: &str) {
    let tab = app.window(window).and_then(|w| w.active_tab());
    let url = app.current_url(window).unwrap_or_default();
    let is_site = url.starts_with("http://") || url.starts_with("https://");
    let send = |app: &mut App, cmd: Command| {
        if let Err(e) = handle(app, window, key, Surface::Chrome, cmd) {
            app.toast_all(&e);
        }
    };
    let open = |app: &mut App, page: InternalPage| open_internal(app, window, page);
    if matches!(id, "shield" | "block" | "clean" | "site") && !is_site {
        app.toast_all("Open a site first");
        return;
    }
    if let Some(percent) = id.strip_prefix("zoom ").and_then(zoom_percent) {
        crate::actions::with_active_view(app, window, |_, v| v.set_zoom(f64::from(percent) / 100.0));
        return;
    }
    match id {
        "dark" => set_theme(app, Theme::Dark),
        "light" => set_theme(app, Theme::Light),
        "system" => set_theme(app, Theme::System),
        "sidebar" => {
            let layout = &mut app.settings.appearance.tab_layout;
            *layout = if layout == "side" { "top".into() } else { "side".into() };
            app.persist_settings();
            app.apply_settings_to_surfaces();
        }
        "mute" | "unmute" => {
            let ids: Vec<u64> = app.window(window).map(|w| w.strip.tabs().iter().map(|t| t.id.0).collect()).unwrap_or_default();
            for t in ids {
                send(app, Command::MuteTab { id: t, muted: id == "mute" });
            }
        }
        "shield" => {
            let off = crate::hot::with(|h| crate::shield::allowlisted(&h.allowlist, &url)).unwrap_or(false);
            send(app, Command::ShieldToggleSite { enabled: off });
        }
        "block" => crate::picker::start(app, window),
        "clean" => send(app, Command::SiteDataClear),
        "copy" => {
            if is_internal_url(&url) || url.is_empty() {
                app.toast_all("Open a site first");
            } else if let Some(w) = app.window(window) {
                let text = mizu_core::tracking::clean(&url).unwrap_or(url);
                w.post_chrome(&Event::CopyText { text }.to_json());
            }
        }
        "darksite" => {
            let host = crate::tabs::zoom_host(&url);
            if host.is_empty() {
                app.toast_all("Open a site first");
            } else if !crate::theme::is_dark(&app.settings) {
                app.toast_all("Works with the dark theme");
            } else if app.window(window).is_some_and(|w| w.private) {
                // Only for this page: a private window leaves no list of sites behind.
                if let Some(t) = tab.and_then(|t| app.window_mut(window).and_then(|w| w.tabs.get_mut(&t))) {
                    t.auto_dark = !t.auto_dark;
                    if let Some(v) = &t.view {
                        v.set_auto_dark(t.auto_dark);
                    }
                }
            } else {
                let on = !app.settings.appearance.dark_sites.contains(&host);
                app.set_dark_site(&host, on);
            }
        }
        "shot" => {
            if let Some(view) = tab.and_then(|t| hot::view(t.0)) {
                let dir = std::path::PathBuf::from(app.settings.downloads.directory.clone());
                view.capture(move |png| {
                    let dir = if dir.is_absolute() { dir } else { crate::downloads::default_dir() };
                    let saved = !png.is_empty() && save_new(&dir, &format!("Mizu {}", crate::win::local_stamp()), &png).is_ok();
                    crate::queue::with_app(move |app| app.toast_all(if saved { "Picture saved to Downloads" } else { "Could not save the picture" }));
                });
            }
        }
        "split" => {
            if let Some(t) = tab {
                send(app, Command::SplitOpen { tab: t.0 });
            }
        }
        "pin" => {
            let pinned = tab.and_then(|t| app.window(window)?.strip.get(t).map(|x| x.pinned));
            if let (Some(t), Some(pinned)) = (tab, pinned) {
                send(app, Command::PinTab { id: t.0, pinned: !pinned });
            }
        }
        "duplicate" => {
            if let Some(t) = tab {
                send(app, Command::DuplicateTab { id: t.0 });
            }
        }
        "group" => {
            if let Some(t) = tab {
                send(app, Command::GroupCreate { tab: t.0 });
            }
        }
        "sleep" => {
            if let Some(t) = tab {
                send(app, Command::DiscardTab { id: t.0, others: true });
            }
        }
        "only" => {
            if let Some(t) = tab {
                send(app, Command::CloseOtherTabs { id: t.0 });
            }
        }
        "reload" => {
            if let Some(t) = tab {
                reload_tab(app, window, t, true);
            }
        }
        "site" => {
            let host = mizu_core::omnibox::host_of(&url).unwrap_or_default();
            let host: String = url::form_urlencoded::byte_serialize(host.as_bytes()).collect();
            app.open_tab(window, format!("mizu://site/?host={host}"), OpenOptions { activate: true, popup: false, load_now: true, adjacent: true, parent: None });
        }
        "print" => send(app, Command::Print),
        "lists" => {
            send(app, Command::FiltersUpdate { force: true });
            app.toast_all("Updating filter lists…");
        }
        "restart" => send(app, Command::RestartBrowser),
        "private" => run_shortcut(app, window, Shortcut::NewPrivateWindow),
        "window" => run_shortcut(app, window, Shortcut::NewWindow),
        "reopen" => run_shortcut(app, window, Shortcut::ReopenClosedTab),
        "find" => run_shortcut(app, window, Shortcut::Find),
        "pause" => run_shortcut(app, window, Shortcut::MediaToggle),
        "next" => run_shortcut(app, window, Shortcut::MediaNext),
        "bookmark" => run_shortcut(app, window, Shortcut::BookmarkPage),
        "bar" => run_shortcut(app, window, Shortcut::ToggleBookmarksBar),
        "fullscreen" => run_shortcut(app, window, Shortcut::Fullscreen),
        "zoom" => run_shortcut(app, window, Shortcut::ZoomReset),
        "wipe" => run_shortcut(app, window, Shortcut::ClearData),
        "settings" => open(app, InternalPage::Settings),
        "history" => open(app, InternalPage::History),
        "downloads" => open(app, InternalPage::Downloads),
        "bookmarks" => open(app, InternalPage::Bookmarks),
        "passwords" => open(app, InternalPage::Passwords),
        "stats" => open(app, InternalPage::Shield),
        "scripts" => open(app, InternalPage::Scripts),
        "fingerprint" => open(app, InternalPage::Fingerprint),
        "import" => open(app, InternalPage::Import),
        "new" => open(app, InternalPage::WhatsNew),
        "about" => open(app, InternalPage::About),
        "welcome" => open(app, InternalPage::Welcome),
        _ => tracing::warn!(id, "unknown quick command"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_keys_exist() {
        let mut seen = std::collections::HashSet::new();
        for c in COMMANDS {
            assert!(seen.insert(c.name), "{} twice", c.name);
            assert!(c.action.is_empty() || crate::shortcuts::ACTIONS.iter().any(|a| a.id == c.action), "{}", c.action);
        }
    }

    #[test]
    fn finds_by_name_title_and_russian_words() {
        let s = Settings::default();
        let first = |q: &str| find(&s, q).first().map(|x| x.url.clone()).unwrap_or_default();
        assert_eq!(first("dark"), "mizu-cmd:dark");
        assert_eq!(first("мута"), "");
        assert_eq!(first("звук выключить"), "mizu-cmd:mute");
        assert_eq!(first("заблокировать"), "mizu-cmd:block");
        assert_eq!(first("history"), "mizu-cmd:history");
        assert_eq!(first("zoom 150%"), "mizu-cmd:zoom 150");
        assert_ne!(first("zoom 9000"), "mizu-cmd:zoom 9000");
        assert_eq!(find(&s, "").len(), COMMANDS.len());
        assert_eq!(find(&s, "private")[0].keys, "Ctrl+Shift+N");
    }

    #[test]
    fn plain_words_only_match_when_clear() {
        let s = Settings::default();
        assert_eq!(guess(&s, "dark theme").unwrap().url, "mizu-cmd:dark");
        assert_eq!(guess(&s, "тёмная тема").unwrap().url, "mizu-cmd:dark");
        assert!(guess(&s, "dar").is_none());
        assert!(guess(&s, "rust lifetimes").is_none());
    }

    #[test]
    fn slash_and_angle_ask_for_commands() {
        assert_eq!(query("/ mute "), Some("mute"));
        assert_eq!(query(">mute"), Some("mute"));
        assert_eq!(query("mute"), None);
    }
}
