//! "Block an element": the user points at something on the page and Mizu writes the hiding
//! rule (`example.com##.banner`) into "My rules".

use crate::app::App;
use crate::hot::{self, Role};
use mizu_core::ids::WindowId;
use mizu_engine::ViewKey;
use serde_json::{Value, json};

const SCRIPT: &str = include_str!("../../../assets/ui/shared/picker.js");

pub fn start(app: &mut App, window: WindowId) {
    let url = app.current_url(window).unwrap_or_default();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        app.toast_all("Open a site first");
        return;
    }
    let off = !app.settings.privacy.content_blocking || hot::with(|h| crate::shield::allowlisted(&h.allowlist, &url)).unwrap_or(false);
    if off {
        app.toast_all("Turn Shield on for this site first");
        return;
    }
    let Some(tab) = app.window(window).and_then(|w| w.active_tab()) else { return };
    let Some(view) = hot::view(tab.0) else { return };
    let token = crate::scripts::random_token();
    let text = if hot::with(|h| h.ui_ru).unwrap_or(false) {
        json!({
            "title": "Что скрыть?", "hint": "Наведите на рекламу или блок и нажмите. Esc — отмена.",
            "chosen": "Скрыть это?", "count": "Подходит элементов: {n}. Правило сохранится для этого сайта.",
            "wider": "Шире", "narrower": "Уже", "block": "Скрыть", "cancel": "Отмена",
        })
    } else {
        json!({
            "title": "What should go?", "hint": "Point at an ad or a block and click. Esc cancels.",
            "chosen": "Hide this?", "count": "Matching elements: {n}. The rule is saved for this site.",
            "wider": "Wider", "narrower": "Narrower", "block": "Hide", "cancel": "Cancel",
        })
    };
    view.execute_script(&SCRIPT.replace("__MIZU_TOKEN__", &json!(token).to_string()).replace("__MIZU_TEXT__", &text.to_string()));
    view.focus();
    hot::with(|h| h.pick_tokens.insert(tab.0, token));
}

/// The rule for a selector sent by the page, or `None` when it is not a plain CSS selector
/// (a page must not be able to smuggle in scriptlets, exceptions or more lines).
fn rule(source: &str, selector: &str) -> Option<String> {
    let host = mizu_core::omnibox::host_of(source).filter(|_| source.starts_with("https://") || source.starts_with("http://"))?;
    let host = crate::shield::normalize_host(&host);
    let s = selector.trim();
    let plain = !s.is_empty()
        && s.len() <= 600
        && s.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '#' | '.' | '\\'))
        && !s.chars().any(|c| c.is_control() || matches!(c, '{' | '}' | '<' | '@' | '"' | '\''))
        && !s.contains("##")
        && !s.contains("#@#");
    (plain && !host.is_empty()).then(|| format!("{host}##{s}"))
}

/// `{"mizu_pick": …}` from the page the picker runs in.
pub fn on_pick(app: &mut App, key: ViewKey, source: &str, value: &Value) {
    let raw = &value["mizu_pick"];
    let token = raw["token"].as_str().unwrap_or_default();
    let valid = hot::with(|h| {
        let ok = h.pick_tokens.get(&key).is_some_and(|t| t == token);
        if ok {
            h.pick_tokens.remove(&key);
        }
        ok
    });
    if valid != Some(true) {
        return;
    }
    let Some(rule) = rule(source, raw["selector"].as_str().unwrap_or_default()) else {
        app.toast_all("This element cannot be blocked");
        return;
    };
    let Some(Role::Tab { window, .. }) = hot::role(key) else { return };
    if app.window(window).is_some_and(|w| w.private) {
        // Nothing about a private visit is written down.
        app.toast_all("Hidden on this page. Private windows save no rules.");
        return;
    }
    let rules = &mut app.settings.privacy.custom_rules;
    if !rules.lines().any(|l| l.trim() == rule) {
        if !rules.is_empty() && !rules.ends_with('\n') {
            rules.push('\n');
        }
        rules.push_str(&rule);
        rules.push('\n');
        app.persist_settings();
        app.apply_settings_to_surfaces();
        crate::shield::rebuild(&app.paths, &app.settings.privacy, app.worker.clone(), false, false);
    }
    app.toast_all("Hidden. The rule is in Settings, Shield, My rules.");
}

#[cfg(test)]
mod tests {
    use super::rule;

    #[test]
    fn writes_a_rule_for_the_page_that_sent_it() {
        assert_eq!(rule("https://www.a.example/x", "div.ad > a:nth-of-type(2)").as_deref(), Some("a.example##div.ad > a:nth-of-type(2)"));
        assert_eq!(rule("https://a.example/", "#promo").as_deref(), Some("a.example###promo"));
    }

    #[test]
    fn refuses_anything_but_a_selector() {
        for s in ["", "+js(evil)", "a\n||b^", "a{color:red}", "^script", "a##b", "a</style>", "div[style=\"x\"]"] {
            assert!(rule("https://a.example/", s).is_none(), "{s}");
        }
        assert!(rule("mizu://settings/", "div").is_none());
        assert!(rule("file:///C:/x.html", "div").is_none());
    }
}
