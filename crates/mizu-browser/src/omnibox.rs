//! Address-bar suggestions. Everything is computed locally from history, bookmarks and
//! internal pages – nothing typed is sent to a suggestion service.

use mizu_core::internal::InternalPage;
use mizu_core::omnibox::{OmniboxAction, classify, display_url, search_url};
use mizu_settings::Settings;
use mizu_storage::Storage;
use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Suggestion {
    /// `navigate`, `search`, `history`, `bookmark`, `internal`, `tab` (switch to an open
    /// tab, url `mizu-tab:<window>:<tab>`), `calc` (url `mizu-calc:<result>`), `command`
    /// (url `mizu-cmd:<id>`, see [`crate::quick`]), `engine` (url `mizu-fill:<text to type>`)
    pub kind: &'static str,
    pub title: String,
    pub url: String,
    pub display: String,
    /// Commands: their icon and the keys that do the same.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub icon: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub keys: String,
}

const MAX: usize = 8;

/// Rows when commands are listed.
const MAX_COMMANDS: usize = 12;

/// Resolves `@keyword query` to an engine-specific search.
pub fn keyword_search(settings: &Settings, input: &str) -> Option<(String, String)> {
    let (kw, rest) = input.trim().split_once(char::is_whitespace)?;
    if !kw.starts_with('@') || rest.trim().is_empty() {
        return None;
    }
    let engine = settings
        .search
        .all_engines()
        .into_iter()
        .find(|e| !e.keyword.is_empty() && e.keyword.eq_ignore_ascii_case(kw))?;
    Some((engine.name, search_url(&engine.template, rest.trim())))
}

/// URL the omnibox should open for raw input.
pub fn resolve_input(settings: &Settings, input: &str) -> Option<String> {
    if let Some((_, url)) = keyword_search(settings, input) {
        return Some(url);
    }
    mizu_core::omnibox::resolve(input, &settings.search.active_engine().template)
}

fn scoped(storage: Option<&Storage>, scope: &str, q: &str, open_tabs: &[OpenTab]) -> Vec<Suggestion> {
    let lower = q.to_lowercase();
    let page = |kind, title: String, url: String| Suggestion {
        kind,
        title: if title.is_empty() { display_url(&url) } else { title },
        display: display_url(&url),
        url,
        ..Suggestion::default()
    };
    match (scope, storage) {
        ("%", _) => open_tabs
            .iter()
            .filter(|(_, _, title, url)| title.to_lowercase().contains(&lower) || display_url(url).to_lowercase().contains(&lower))
            .take(MAX)
            .map(|(w, t, title, url)| Suggestion { url: format!("mizu-tab:{w}:{t}"), ..page("tab", title.clone(), url.clone()) })
            .collect(),
        ("*", Some(s)) => s.search_bookmarks(q, MAX).unwrap_or_default().into_iter().filter_map(|b| Some(page("bookmark", b.title, b.url?))).collect(),
        (_, Some(s)) => s.suggest_history(q, MAX).unwrap_or_default().into_iter().map(|h| page("history", h.title, h.url)).collect(),
        _ => Vec::new(),
    }
}

/// An open tab the address bar can switch to: (window, tab, title, url).
pub type OpenTab = (u64, u64, String, String);

pub fn suggest(settings: &Settings, storage: Option<&Storage>, input: &str, open_tabs: &[OpenTab]) -> Vec<Suggestion> {
    let text = input.trim();
    let mut out: Vec<Suggestion> = Vec::new();
    if text.is_empty() {
        return out;
    }
    let engine = settings.search.active_engine();

    // Commands: "/mute", "> очистить куки". A "/" that names none is an ordinary search.
    if let Some(q) = crate::quick::query(text) {
        out = crate::quick::find(settings, q);
        if !out.is_empty() {
            out.truncate(MAX_COMMANDS);
            return out;
        }
    }
    // "@" lists the search engines; choosing one leaves its keyword in the box.
    if text.starts_with('@') && !input.contains(char::is_whitespace) {
        let q = text.to_lowercase();
        out = settings
            .search
            .all_engines()
            .into_iter()
            .filter(|e| !e.keyword.is_empty() && (e.keyword.to_lowercase().starts_with(&q) || e.name.to_lowercase().starts_with(&q[1..])))
            .map(|e| Suggestion { kind: "engine", title: e.name, url: format!("mizu-fill:{} ", e.keyword), display: e.keyword, ..Suggestion::default() })
            .take(MAX_COMMANDS)
            .collect();
        if !out.is_empty() {
            return out;
        }
    }
    // One place only: "* text" bookmarks, "^ text" history, "% text" open tabs.
    if let Some((scope, q)) = text.split_once(' ').filter(|(s, q)| matches!(*s, "*" | "^" | "%") && !q.trim().is_empty()) {
        return scoped(storage, scope, q.trim(), open_tabs);
    }

    // 1. What the user typed.
    if let Some((name, url)) = keyword_search(settings, text) {
        out.push(Suggestion { kind: "search", title: format!("Search {name}"), display: text.to_owned(), url, ..Suggestion::default() });
    } else {
        match classify(text) {
            Some(OmniboxAction::Navigate(url)) => out.push(Suggestion {
                kind: "navigate",
                title: display_url(&url),
                display: url.clone(),
                url,
                ..Suggestion::default()
            }),
            Some(OmniboxAction::Search(q)) => out.push(Suggestion {
                kind: "search",
                title: q.clone(),
                display: format!("Search {}", engine.name),
                url: search_url(&engine.template, &q),
                ..Suggestion::default()
            }),
            None => {}
        }
    }

    // 1b. Arithmetic and unit conversion: the answer, copied on Enter.
    if let Some(result) = mizu_core::calc::evaluate(text).or_else(|| mizu_core::calc::convert(text)) {
        out.insert(0, Suggestion { kind: "calc", title: format!("= {result}"), display: text.to_owned(), url: format!("mizu-calc:{result}"), ..Suggestion::default() });
    }

    // 1c. A command said in plain words ("dark theme"), under what Enter would do anyway.
    if let Some(cmd) = crate::quick::guess(settings, text) {
        out.push(cmd);
    }

    // 2. Internal pages by name.
    let lower = text.to_lowercase();

    // 2b. Tabs that are already open.
    if lower.chars().count() >= 2 {
        let mut n = 0;
        for (w, t, title, url) in open_tabs {
            if n >= 2 {
                break;
            }
            if title.to_lowercase().contains(&lower) || display_url(url).to_lowercase().contains(&lower) {
                out.push(Suggestion { kind: "tab", title: if title.is_empty() { display_url(url) } else { title.clone() }, display: "Switch to this tab".into(), url: format!("mizu-tab:{w}:{t}"), ..Suggestion::default() });
                n += 1;
            }
        }
    }
    for page in InternalPage::ALL {
        if matches!(page, InternalPage::Blocked) {
            continue;
        }
        if page.title().to_lowercase().starts_with(&lower) || page.host().starts_with(&lower) {
            out.push(Suggestion {
                kind: "internal",
                title: page.title().to_owned(),
                display: page.url(),
                url: page.url(),
                ..Suggestion::default()
            });
        }
    }

    // 3. Bookmarks and history.
    if settings.search.local_suggestions {
        if let Some(storage) = storage {
            for b in storage.search_bookmarks(text, 3).unwrap_or_default() {
                if let Some(url) = b.url {
                    out.push(Suggestion { kind: "bookmark", title: b.title, display: display_url(&url), url, ..Suggestion::default() });
                }
            }
            for h in storage.suggest_history(text, MAX).unwrap_or_default() {
                let title = if h.title.is_empty() { display_url(&h.url) } else { h.title };
                out.push(Suggestion { kind: "history", title, display: display_url(&h.url), url: h.url, ..Suggestion::default() });
            }
        }
    }

    // De-duplicate by URL, keeping the first (highest-priority) entry.
    let mut seen = std::collections::HashSet::new();
    out.retain(|s| seen.insert(s.url.clone()));
    out.truncate(MAX);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_typed_url_and_history() {
        let settings = Settings::default();
        let mut storage = Storage::in_memory().unwrap();
        storage.record_visit("https://example.com/docs", "Example docs").unwrap();
        let s = suggest(&settings, Some(&storage), "example.com", &[]);
        assert_eq!(s[0].kind, "navigate");
        assert!(s.iter().any(|x| x.kind == "history"));

        let s = suggest(&settings, Some(&storage), "rust lifetimes", &[]);
        assert_eq!(s[0].kind, "search");
        assert!(s[0].url.starts_with("https://duckduckgo.com/"));

        let s = suggest(&settings, None, "sett", &[]);
        assert!(s.iter().any(|x| x.url == "mizu://settings/"));
    }

    #[test]
    fn open_tabs_and_calculator() {
        let settings = Settings::default();
        let tabs = vec![(1, 7, "Inbox — Mail".to_owned(), "https://mail.example.com/".to_owned())];
        let s = suggest(&settings, None, "inbox", &tabs);
        assert!(s.iter().any(|x| x.kind == "tab" && x.url == "mizu-tab:1:7"));
        let s = suggest(&settings, None, "2+2*3", &tabs);
        assert_eq!(s[0].kind, "calc");
        assert_eq!(s[0].url, "mizu-calc:8");
        let s = suggest(&settings, None, "10 km in mi", &tabs);
        assert_eq!(s[0].url, "mizu-calc:6.2137 mi");
        let s = suggest(&settings, None, "> звук выключить", &tabs);
        assert_eq!(s[0].url, "mizu-cmd:mute");
        let s = suggest(&settings, None, "/", &tabs);
        assert_eq!(s.len(), MAX_COMMANDS, "a bare / lists commands");
        let s = suggest(&settings, None, "/r/rust", &tabs);
        assert_eq!(s[0].kind, "search", "not a command: search as before");
        let s = suggest(&settings, None, "dark theme", &tabs);
        assert_eq!((s[0].kind, s[1].kind), ("search", "command"), "Enter still searches");
    }

    #[test]
    fn engines_and_scopes() {
        let settings = Settings::default();
        let tabs = vec![(1, 7, "Inbox — Mail".to_owned(), "https://mail.example.com/".to_owned())];
        let s = suggest(&settings, None, "@", &tabs);
        assert!(s.len() > 1 && s.iter().all(|x| x.kind == "engine" && x.url.starts_with("mizu-fill:@")));
        let mut storage = Storage::in_memory().unwrap();
        storage.record_visit("https://example.com/docs", "Example docs").unwrap();
        let s = suggest(&settings, Some(&storage), "^ docs", &tabs);
        assert!(s.len() == 1 && s[0].kind == "history");
        let s = suggest(&settings, Some(&storage), "% inbox", &tabs);
        assert!(s.len() == 1 && s[0].url == "mizu-tab:1:7");
    }

    #[test]
    fn keyword_engines() {
        let settings = Settings::default();
        let url = resolve_input(&settings, "@w Rust (language)").unwrap();
        assert!(url.starts_with("https://en.wikipedia.org/"));
        assert!(resolve_input(&settings, "@unknown x").unwrap().starts_with("https://duckduckgo.com/"));
    }
}

// ───────────────────────────── Search engine suggestions ─────────────────────────────

static LATEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Asks the search engine for suggestions after a short pause in typing. Only the newest
/// request survives; results arrive as `WorkerResult::SearchSuggestions`.
pub fn fetch_remote(window: mizu_core::ids::WindowId, query: &str, template: &'static str, sender: crate::queue::WorkerSender) {
    use std::sync::atomic::Ordering;
    let seq = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    let query = query.to_owned();
    if query.is_empty() || query.len() > 200 {
        return;
    }
    std::thread::Builder::new()
        .name("mizu-suggest".into())
        .spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(120));
            if LATEST.load(Ordering::SeqCst) != seq {
                return;
            }
            let url = search_url(template, &query);
            let Ok(bytes) = mizu_privacy::fetch_https_bytes(&url, 64 * 1024) else { return };
            let items = parse_opensearch(&bytes);
            if LATEST.load(Ordering::SeqCst) == seq && !items.is_empty() {
                sender.send(crate::queue::WorkerResult::SearchSuggestions { window, query, items });
            }
        })
        .ok();
}

/// `["query", ["a", "b", …], …]` → `["a", "b", …]` (some engines answer in Windows-1251/Latin-1
/// only when asked; we request UTF-8 and drop anything unreadable).
pub fn parse_opensearch(bytes: &[u8]) -> Vec<String> {
    let Ok(text) = std::str::from_utf8(bytes) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return Vec::new() };
    v.get(1)
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|s| s.as_str()).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).take(8).collect())
        .unwrap_or_default()
}

impl crate::app::App {
    pub fn merge_search_suggestions(&mut self, window: mizu_core::ids::WindowId, query: &str, items: Vec<String>) {
        let engine = self.settings.search.active_engine();
        let Some(w) = self.window_mut(window) else { return };
        if w.omnibox_query.trim() != query || !w.flyout.is_open(mizu_ui::protocol::FlyoutKind::Omnibox) {
            return;
        }
        let lower = query.to_lowercase();
        let mut extra: Vec<Suggestion> = Vec::new();
        for s in items {
            let l = s.to_lowercase();
            if l == lower || w.suggestions.iter().chain(extra.iter()).any(|x| x.kind == "search" && x.title.to_lowercase() == l) {
                continue;
            }
            extra.push(Suggestion { kind: "suggest", url: search_url(&engine.template, &s), title: s, display: String::new(), ..Suggestion::default() });
            if extra.len() == 5 {
                break;
            }
        }
        if extra.is_empty() {
            return;
        }
        let at = 1.min(w.suggestions.len());
        let tail = w.suggestions.split_off(at);
        w.suggestions.extend(extra);
        w.suggestions.extend(tail);
        w.suggestions.truncate(12);
        let anchor = w.omnibox_anchor;
        let data = serde_json::json!({ "items": w.suggestions, "selected": 0, "width": anchor.width });
        w.post_chrome(&mizu_ui::Event::Suggestions { items: data["items"].clone() }.to_json());
        self.show_flyout(window, mizu_ui::protocol::FlyoutKind::Omnibox, anchor, data, None);
    }
}

#[cfg(test)]
mod remote_tests {
    #[test]
    fn parses_opensearch_answers() {
        assert_eq!(super::parse_opensearch(br#"["rust",["rust lang","rust game"]]"#), vec!["rust lang", "rust game"]);
        assert_eq!(super::parse_opensearch("[\"мизу\",[\"мизу браузер\"],[],[]]".as_bytes()), vec!["мизу браузер"]);
        assert!(super::parse_opensearch(b"<html>").is_empty());
    }
}
