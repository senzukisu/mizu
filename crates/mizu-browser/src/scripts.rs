//! Per-navigation document scripts: Global Privacy Control, cosmetic filtering, uBlock
//! scriptlets and Mizu Scripts (userscripts); plus the userscript install flow.

use crate::hot::Hot;
use crate::queue::{WorkerResult, WorkerSender};
use mizu_engine::ViewKey;
use mizu_userscripts::{GmMessage, ScriptMeta, build_injection};
use std::hash::{BuildHasher, Hasher};

/// Picture-in-picture: a small button over videos (in a closed shadow root so pages cannot
/// style or script it) and Alt+Shift+P. Clicking or pressing keys is a real user gesture, which
/// the Picture-in-Picture API requires. `disablePictureInPicture` is overridden, like Firefox.
const PIP_SCRIPT: &str = r#"(()=>{const C=__MIZU_PIP__;if(!('requestPictureInPicture' in HTMLVideoElement.prototype))return;
let host=null,btn=null,target=null,hideT=0,raf=0,px=0,py=0;
const NS='http://www.w3.org/2000/svg';
// Built with DOM calls only: sites with Trusted Types (YouTube) forbid innerHTML.
function icon(){const s=document.createElementNS(NS,'svg');const set=(e,a)=>{for(const k in a)e.setAttribute(k,a[k]);return e;};
set(s,{viewBox:'0 0 24 24',width:'16',height:'16',fill:'none',stroke:'currentColor','stroke-width':'1.8','stroke-linejoin':'round'});
s.append(set(document.createElementNS(NS,'rect'),{x:'2.5',y:'4.5',width:'19',height:'15',rx:'2.5'}),set(document.createElementNS(NS,'rect'),{x:'12',y:'11.5',width:'7',height:'5.5',rx:'1.2',fill:'currentColor',stroke:'none'}));return s;}
function ui(){if(host&&host.isConnected)return;host=document.createElement('mizu-pip');const root=host.attachShadow({mode:'closed'});
const st=document.createElement('style');st.textContent=':host{all:initial;position:fixed;z-index:2147483647;display:none}button{all:initial;display:flex;align-items:center;gap:6px;padding:'+(C.compact?'7px':'6px 11px 6px 9px')+';border-radius:999px;background:rgba(18,24,32,.84);color:#fff;font:600 12px/1 "Segoe UI",system-ui,sans-serif;cursor:pointer;-webkit-backdrop-filter:blur(8px);backdrop-filter:blur(8px);box-shadow:0 2px 12px rgba(0,0,0,.4);opacity:.94;transition:opacity .15s,transform .15s}button:hover{opacity:1;transform:scale(1.06)}';
btn=document.createElement('button');btn.title='Picture in picture (Alt+Shift+P)';btn.append(icon());
if(!C.compact){const t=document.createElement('span');t.textContent='PiP';btn.append(t);}
btn.addEventListener('click',e=>{e.preventDefault();e.stopPropagation();toggle(target);},true);
for(const ev of ['mousedown','mouseup','pointerdown','pointerup','dblclick'])btn.addEventListener(ev,e=>e.stopPropagation(),true);
host.addEventListener('mouseenter',()=>clearTimeout(hideT));
root.append(st,btn);(document.body||document.documentElement).appendChild(host);}
function hide(ms){clearTimeout(hideT);hideT=setTimeout(()=>{if(host)host.style.display='none';target=null;},ms);}
function place(v){const r=v.getBoundingClientRect();if(r.width<200||r.height<120){hide(0);return;}ui();clearTimeout(hideT);target=v;host.style.display='block';
const w=btn.offsetWidth||64;host.style.top=Math.max(8,r.top+12)+'px';host.style.left=(C.position==='top-left'?Math.max(8,r.left+12):Math.max(8,r.right-w-12))+'px';}
async function toggle(v){try{if(document.pictureInPictureElement){await document.exitPictureInPicture();return;}if(!v)return;
v.disablePictureInPicture=false;v.removeAttribute('disablepictureinpicture');await v.requestPictureInPicture();}catch(e){console.warn('[Mizu PiP]',e);}}
function best(){const vs=[...document.querySelectorAll('video')].filter(v=>v.readyState>0);vs.sort((a,b)=>(!b.paused)-(!a.paused)||b.clientWidth*b.clientHeight-a.clientWidth*a.clientHeight);return vs[0];}
// Players cover the video with their own controls, so look underneath the pointer.
function videoAt(x,y){for(const el of document.elementsFromPoint(x,y)){if(el.tagName==='VIDEO')return el;if(host&&el===host)return target;}
return [...document.querySelectorAll('video')].find(v=>{const r=v.getBoundingClientRect();return x>=r.left&&x<=r.right&&y>=r.top&&y<=r.bottom;})||null;}
function check(){raf=0;const v=videoAt(px,py);if(v)place(v);else if(target)hide(700);}
if(C.button){document.addEventListener('mousemove',e=>{px=e.clientX;py=e.clientY;if(!raf)raf=requestAnimationFrame(check);},{capture:true,passive:true});
document.addEventListener('scroll',()=>{if(host&&host.style.display!=='none')hide(0);},{capture:true,passive:true});}
document.addEventListener('keydown',e=>{if(e.altKey&&e.shiftKey&&e.code==='KeyP'){e.preventDefault();toggle(best());}},true);
// Buttons in the picture-in-picture window: previous/next video and 10-second skips.
function clickFirst(sels){for(const s of sels){const el=document.querySelector(s);if(el&&el.offsetParent!==null&&!el.disabled&&el.getAttribute('aria-disabled')!=='true'){el.click();return true;}}return false;}
function otherVideo(v,dir){const vs=[...document.querySelectorAll('video')].filter(x=>x.readyState>0&&x!==v);if(!vs.length)return null;const all=[...document.querySelectorAll('video')];const i=all.indexOf(v);
const after=all.filter((x,j)=>vs.includes(x)&&(dir>0?j>i:j<i));return (dir>0?after[0]:after[after.length-1])||null;}
async function switchTo(v,dir){const sels=dir>0?['.ytp-next-button','[aria-label="Next"]','[aria-label="Next video"]','[data-testid="next-button"]','button[title^="Next"]']:['.ytp-prev-button','[aria-label="Previous"]','[aria-label="Previous video"]','[data-testid="previous-button"]','button[title^="Previous"]'];
if(clickFirst(sels))return;const o=otherVideo(v,dir);if(o){try{await o.requestPictureInPicture();o.play().catch(()=>{});}catch(e){console.warn('[Mizu PiP]',e);}}else if(dir<0){v.currentTime=0;}}
function controls(v){if(!C.controls||!('mediaSession' in navigator))return;const ms=navigator.mediaSession;const set=(a,f)=>{try{ms.setActionHandler(a,f);}catch(_){}};
set('previoustrack',()=>switchTo(v,-1));set('nexttrack',()=>switchTo(v,1));
set('seekbackward',d=>{v.currentTime=Math.max(0,v.currentTime-((d&&d.seekOffset)||10));});set('seekforward',d=>{v.currentTime=Math.min(v.duration||1e9,v.currentTime+((d&&d.seekOffset)||10));});}
document.addEventListener('enterpictureinpicture',e=>controls(e.target),true);
})();"#;

/// Unpredictable token for the userscript message channel (SipHash with OS-random keys).
pub fn random_token() -> String {
    let a = std::collections::hash_map::RandomState::new().build_hasher().finish();
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(a);
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
    );
    format!("{a:016x}{:016x}", h.finish())
}

fn js_str(s: &str) -> String {
    serde_json::to_string(s)
        .unwrap_or_else(|_| "\"\"".into())
        .replace("</", "<\\/")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// Builds the document-start script for a top-level navigation to `uri`, or `None` if nothing
/// needs injecting.
/// Adds a stylesheet to the page as early as possible, also where the site's security policy
/// forbids `<style>`.
fn style_script(css: &str) -> String {
    format!(
        "(()=>{{const css={css};const add=()=>{{const s=document.createElement('style');s.setAttribute('data-mizu','shield');s.textContent=css;(document.head||document.documentElement).appendChild(s);if(!s.sheet)try{{const c=new CSSStyleSheet();c.replaceSync(css);document.adoptedStyleSheets=[...document.adoptedStyleSheets,c];}}catch(e){{}}}};\
         if(document.documentElement)add();else new MutationObserver((m,o)=>{{if(document.documentElement){{o.disconnect();add();}}}}).observe(document,{{childList:true}});}})();",
        css = js_str(css)
    )
}

/// Settings → Experimental: small changes to web pages.
#[derive(Default)]
pub struct PageTweaks {
    dim_pictures: bool,
    unlock_copy: bool,
    hide_shorts: bool,
}

impl PageTweaks {
    pub fn new(settings: &mizu_settings::Settings) -> Self {
        let labs = &settings.labs;
        Self { dim_pictures: labs.dim_pictures && crate::theme::is_dark(settings), unlock_copy: labs.unlock_copy, hide_shorts: labs.hide_shorts }
    }

    fn push_into(&self, uri: &str, parts: &mut Vec<String>) {
        if self.dim_pictures {
            parts.push(style_script(
                "img,video,picture>img{filter:brightness(.78);transition:filter .2s}img:hover,video:hover,:fullscreen video,video:fullscreen{filter:none}",
            ));
        }
        if self.hide_shorts && mizu_storage::url_host(uri).is_some_and(|h| h == "youtube.com" || h == "m.youtube.com") {
            parts.push(style_script(SHORTS_CSS));
        }
        if self.unlock_copy {
            parts.push(UNLOCK_COPY_SCRIPT.into());
        }
    }
}

const SHORTS_CSS: &str = "ytd-reel-shelf-renderer,ytd-rich-section-renderer:has(ytd-rich-shelf-renderer[is-shorts]),ytd-rich-shelf-renderer[is-shorts],\
grid-shelf-view-model:has(ytm-shorts-lockup-view-model),ytd-guide-entry-renderer:has(a[title='Shorts']),ytd-mini-guide-entry-renderer:has(a[title='Shorts']),\
yt-tab-shape[tab-title='Shorts'],ytd-video-renderer:has(a[href^='/shorts/']),ytm-reel-shelf-renderer,ytm-pivot-bar-item-renderer:has(.pivot-shorts){display:none!important}";

/// Sites that forbid copying cancel these events: Mizu hears them first and keeps them away
/// from the page. Editors and games that draw their own menus lose them too, hence experimental.
const UNLOCK_COPY_SCRIPT: &str = r"(()=>{const own=(e)=>{const t=e.target;return t&&t.closest&&t.closest('input,textarea,[contenteditable],canvas');};
for(const n of ['contextmenu','copy','cut','selectstart'])window.addEventListener(n,(e)=>{if(!own(e))e.stopImmediatePropagation();},true);
const css='body,body *:not(input):not(textarea):not(button){-webkit-user-select:text!important;user-select:text!important}';
const add=()=>{try{const c=new CSSStyleSheet();c.replaceSync(css);document.adoptedStyleSheets=[...document.adoptedStyleSheets,c];}catch(e){}};
if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',add,{once:true});else add();})();";

pub fn document_script(h: &mut Hot, key: ViewKey, uri: &str) -> Option<String> {
    let origin = mizu_core::omnibox::origin_of(uri)?;
    let mut parts: Vec<String> = Vec::new();

    if h.global_privacy_control {
        parts.push(
            "try{Object.defineProperty(Navigator.prototype,'globalPrivacyControl',{get:()=>true,configurable:true});}catch(e){}"
                .into(),
        );
    }

    if h.content_blocking && !crate::shield::allowlisted(&h.allowlist, uri) {
        if let Some(blocker) = &h.blocker {
            let cosmetic = blocker.cosmetic(uri);
            if !cosmetic.css.is_empty() {
                parts.push(style_script(&cosmetic.css));
            }
            if !cosmetic.script.is_empty() {
                parts.push(format!("try{{\n{}\n}}catch(e){{}}", cosmetic.script));
            }
            if !cosmetic.procedural.is_empty() {
                let list = format!("[{}]", cosmetic.procedural.join(","));
                parts.push(PROCEDURAL_SCRIPT.replace("__MIZU_FILTERS__", &list.replace("</", "<\\/")));
            }
            if cosmetic.generichide {
                h.cosmetic_pages.remove(&key);
            } else {
                let token = random_token();
                h.cosmetic_pages.insert(key, (token.clone(), cosmetic.exceptions));
                parts.push(GENERIC_SCRIPT.replace("__MIZU_TOKEN__", &token));
            }
        } else {
            h.cosmetic_pages.remove(&key);
        }
    } else {
        h.cosmetic_pages.remove(&key);
    }

    h.page_tweaks.push_into(uri, &mut parts);

    // The shortcut always works; the hover button follows the settings.
    parts.push(PIP_SCRIPT.replace("__MIZU_PIP__", &h.pip_config));

    // Media hub: report what plays, accept play/pause/next/volume from the browser.
    if h.media_hub {
        let token = h.media_tokens.entry(key).or_insert_with(random_token).clone();
        parts.push(crate::media::script(&token, h.site_volumes.get(&origin).copied()));
    } else {
        h.media_tokens.remove(&key);
    }

    // Mizu Passwords: notice submitted logins (never in private windows).
    if h.password_capture && !h.private.contains(&key) {
        let token = h.pw_tokens.entry(key).or_insert_with(random_token).clone();
        parts.push(crate::passwords::capture_script(&token));
    } else {
        h.pw_tokens.remove(&key);
    }

    let matching: Vec<_> = h
        .scripts
        .matching(uri)
        .into_iter()
        .map(|s| (s, h.scripts.values(&s.id)))
        .collect();
    if !matching.is_empty() {
        let token = random_token();
        let ids = matching.iter().map(|(s, _)| s.id.clone()).collect();
        parts.push(build_injection(&matching, &token, &origin));
        // The previous page's token stays valid: a click on a download starts a navigation that
        // never replaces the page, and its scripts must keep working.
        let tokens = h.gm_tokens.entry(key).or_default();
        tokens.insert(0, (token, ids));
        tokens.truncate(2);
    }

    if parts.is_empty() {
        return None;
    }
    Some(format!(
        "(()=>{{if(window.top!==window)return;if(location.origin!=={origin})return;\n{}\n}})();",
        parts.join("\n"),
        origin = js_str(&origin)
    ))
}

/// What a userscript message asks the browser to do after validation.
pub enum GmAction {
    None,
    OpenTab { url: String, background: bool },
}

/// Validates and applies a `{"mizu_gm": …}` message from web content.
pub fn handle_gm_message(h: &mut Hot, key: ViewKey, json: &serde_json::Value) -> GmAction {
    let Some(raw) = json.get("mizu_gm") else { return GmAction::None };
    let Ok(msg) = serde_json::from_value::<GmMessage>(raw.clone()) else { return GmAction::None };
    let authorised = h
        .gm_tokens
        .get(&key)
        .is_some_and(|t| t.iter().any(|(token, ids)| token == msg.token() && ids.iter().any(|i| i == msg.script_id())));
    if !authorised {
        tracing::warn!(key, "rejected userscript message with invalid token");
        return GmAction::None;
    }
    let sid = msg.script_id().to_owned();
    match msg {
        GmMessage::Set { key: k, value, .. } => {
            if let Err(e) = h.scripts.set_value(&sid, &k, Some(value)) {
                tracing::warn!(error = %e, "GM_setValue failed");
            }
            GmAction::None
        }
        GmMessage::Delete { key: k, .. } => {
            let _ = h.scripts.set_value(&sid, &k, None);
            GmAction::None
        }
        GmMessage::OpenInTab { url, background, .. } => {
            if url.starts_with("https://") || url.starts_with("http://") {
                GmAction::OpenTab { url, background }
            } else {
                GmAction::None
            }
        }
    }
}

/// A downloaded userscript ready to be installed.
#[derive(Debug, Clone)]
pub struct Fetched {
    pub url: String,
    pub source: String,
    pub requires: String,
}

/// Where a script came from, which decides what its `@require` lines may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// A link or an update: everything comes over HTTPS. A `file:` address here would read
    /// the user's files, or make Windows sign in to someone else's file server.
    Web,
    /// A file the user picked.
    Local,
}

/// Downloads a script from `url`, trying repository-page rewrites and mirrors in order.
///
/// `from` says who asked: only a script the user picked on this PC may read other local files.
fn fetch_script_text(url: &str, from: Origin) -> Result<(String, String), String> {
    let candidates = mizu_userscripts::install_candidates(url);
    if candidates.is_empty() {
        return Err("unsupported link".into());
    }
    let mut last_err = String::new();
    for c in &candidates {
        match fetch(c, from) {
            Ok(text) if text.contains("==UserScript==") => return Ok((c.clone(), text)),
            Ok(_) => last_err = "the page does not contain a userscript".into(),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn fetch_requires(meta: &ScriptMeta, from: Origin) -> Result<String, String> {
    let mut requires = String::new();
    for req in &meta.requires {
        let (_, text) = fetch_script_text(req, from)
            .or_else(|_| fetch(req, from).map(|t| (req.clone(), t)))
            .map_err(|e| format!("@require {req}: {e}"))?;
        requires.push_str(&text);
        requires.push_str("\n;\n");
    }
    Ok(requires)
}

/// Downloads userscripts (and their `@require` libraries) from several links on a worker.
/// A file containing several scripts back to back yields several entries.
pub fn fetch_for_install(key: Option<ViewKey>, urls: Vec<String>, sender: WorkerSender) {
    fetch_all(key, urls, Origin::Web, sender);
}

fn fetch_all(key: Option<ViewKey>, urls: Vec<String>, from: Origin, sender: WorkerSender) {
    std::thread::spawn(move || {
        let mut items = Vec::new();
        let mut failures = Vec::new();
        for url in urls.into_iter().filter(|u| !u.trim().is_empty()).take(50) {
            match fetch_script_text(url.trim(), from) {
                Ok((resolved, text)) => {
                    for source in mizu_userscripts::split_scripts(&text) {
                        match ScriptMeta::parse(&source).map_err(|e| e.to_string()).and_then(|m| fetch_requires(&m, from)) {
                            Ok(requires) => items.push(Fetched { url: resolved.clone(), source, requires }),
                            Err(e) => failures.push((url.clone(), e)),
                        }
                    }
                }
                Err(e) => failures.push((url, e)),
            }
        }
        sender.send(WorkerResult::ScriptsFetched { key, items, failures });
    });
}

/// Reads local `.user.js` files (already chosen by the user) on a worker.
pub fn read_files_for_install(key: Option<ViewKey>, paths: Vec<String>, sender: WorkerSender) {
    let urls = paths
        .into_iter()
        .filter_map(|p| url::Url::from_file_path(&p).ok().map(|u| u.to_string()))
        .collect();
    fetch_all(key, urls, Origin::Local, sender);
}

/// Checks scripts for newer versions and downloads the ones that changed.
pub fn check_updates(checks: Vec<mizu_userscripts::UpdateCheck>, reply: Option<(ViewKey, u64)>, sender: WorkerSender) {
    std::thread::spawn(move || {
        let mut updated = Vec::new();
        let mut checked = Vec::new();
        let mut failed = 0;
        for c in checks {
            let result = (|| -> Result<Option<Fetched>, String> {
                let (_, head) = fetch_script_text(&c.check_url, Origin::Web)?;
                let remote = ScriptMeta::parse(&head).map_err(|e| e.to_string())?;
                if mizu_userscripts::compare_versions(&remote.version, &c.version) != std::cmp::Ordering::Greater {
                    return Ok(None);
                }
                let (url, source) = if c.check_url == c.download_url {
                    (c.download_url.clone(), head)
                } else {
                    fetch_script_text(&c.download_url, Origin::Web)?
                };
                let meta = ScriptMeta::parse(&source).map_err(|e| e.to_string())?;
                if meta.identity() != format!("{}::{}", remote.namespace, remote.name) && meta.name != c.name {
                    return Err("downloaded script does not match the installed one".into());
                }
                let requires = fetch_requires(&meta, Origin::Web)?;
                Ok(Some(Fetched { url, source, requires }))
            })();
            match result {
                Ok(Some(f)) => {
                    tracing::info!(script = c.name, "userscript update downloaded");
                    updated.push(f);
                    checked.push(c.id);
                }
                Ok(None) => checked.push(c.id),
                Err(e) => {
                    tracing::warn!(script = c.name, error = %e, "userscript update check failed");
                    failed += 1;
                    checked.push(c.id);
                }
            }
        }
        sender.send(WorkerResult::ScriptUpdates { updated, checked, failed, reply });
    });
}

/// The path of a `file:` address on a local drive (never a network share or a device).
fn local_path(url: &str) -> Option<std::path::PathBuf> {
    use std::path::{Component, Prefix};
    let path = url::Url::parse(url).ok()?.to_file_path().ok()?;
    let on_drive = matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)));
    on_drive.then_some(path)
}

fn fetch(url: &str, from: Origin) -> Result<String, String> {
    if url.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:")) {
        if from == Origin::Web {
            return Err("a script from the web may not use files on this PC".into());
        }
        let path = local_path(url).ok_or("only files on this PC can be used")?;
        return std::fs::read_to_string(path).map_err(|e| e.to_string());
    }
    let url = if url.starts_with("http://") {
        // Upgrade: scripts run with access to pages, so they must not be fetched in clear text.
        url.replacen("http://", "https://", 1)
    } else {
        url.to_owned()
    };
    if !url.starts_with("https://") {
        return Err("only https:// and local files are supported".into());
    }
    mizu_privacy::fetch_https_text(&url).map_err(|e| e.to_string())
}


/// Settings the picture-in-picture script reads (`__MIZU_PIP__`).
pub fn pip_config(m: &mizu_settings::MediaSettings) -> String {
    let position = if m.pip_position == "top-left" { "top-left" } else { "top-right" };
    serde_json::json!({ "button": m.pip_button, "position": position, "compact": m.pip_compact, "controls": m.pip_controls }).to_string()
}

/// The fingerprinting defence script (shared with the check page mizu://fingerprint).
const FINGERPRINT_SCRIPT: &str = include_str!("../../../assets/ui/shared/fingerprint.js");

/// The fingerprinting defence for a view: registered once (before its first page) and kept
/// for every page and frame. Each document derives its key from this run's secret and the
/// top-level site (`location.ancestorOrigins` in frames; only under web pages, so Mizu's own
/// pages and their frames are left alone), so a site sees the same values for
/// the whole session, different sites see different ones, and an embedded tracker cannot
/// match visits across sites. `None` when the defence is off.
pub fn fingerprint_base_script(h: &Hot) -> Option<String> {
    if !h.fingerprinting {
        return None;
    }
    let strict = h.fp_strict;
    let exceptions = serde_json::to_string(&h.fp_exceptions.iter().collect::<Vec<_>>()).unwrap_or_else(|_| "[]".into());
    Some(format!(
        "(()=>{{try{{const anc=location.ancestorOrigins;const topUrl=anc&&anc.length?anc[anc.length-1]:location.href;if(!/^https?:/.test(topUrl))return;let top=location.hostname;         if(anc&&anc.length){{try{{top=new URL(anc[anc.length-1]).hostname;}}catch(e){{}}}}         top=top.toLowerCase().replace(/^www[.]/,'');if({exceptions}.includes(top))return;         let k={secret};for(let i=0;i<top.length;i++)k=Math.imul(k^top.charCodeAt(i),16777619)>>>0;         {FINGERPRINT_SCRIPT}\n;mizuFingerprintProtect(window,k||1,{{strict:{strict},report:true}});}}catch(e){{}}}})();",
        secret = h.fp_secret,
    ))
}

/// The kinds of API the fingerprinting report knows (see `fingerprint.js`).
const FP_APIS: [&str; 9] = ["canvas", "webgl", "audio", "fonts", "screen", "hardware", "devices", "voices", "ua"];
/// At most this many scripts are listed for one page.
const FP_MAX_SCRIPTS: usize = 60;

/// Scripts on a page that read fingerprintable APIs: script address (empty for the page's
/// own inline code) → kinds of API, in `FP_APIS` order.
#[derive(Debug, Default, Clone)]
pub struct FpReport(std::collections::BTreeMap<String, std::collections::BTreeSet<usize>>);

impl FpReport {
    /// Adds one script/API pair; unknown APIs and malformed addresses are ignored.
    pub fn add(&mut self, script: &str, api: &str) {
        let Some(i) = FP_APIS.iter().position(|a| *a == api) else { return };
        let script = script.split(['?', '#']).next().unwrap_or_default();
        let script = if script.starts_with("https://") || script.starts_with("http://") { script.chars().take(200).collect() } else { String::new() };
        if !self.0.contains_key(&script) && self.0.len() >= FP_MAX_SCRIPTS {
            return;
        }
        self.0.entry(script).or_default().insert(i);
    }

    /// `[{script, apis, likely}]`, the scripts that read the most first. "Likely" marks scripts
    /// that read drawing or sound output, or three kinds of API or more.
    pub fn to_json(&self) -> serde_json::Value {
        let mut list: Vec<_> = self.0.iter().collect();
        list.sort_by_key(|(s, apis)| (std::cmp::Reverse(apis.len()), (*s).clone()));
        serde_json::Value::Array(
            list.into_iter()
                .map(|(script, apis)| {
                    let likely = apis.len() >= 3 || (apis.contains(&0) && (apis.contains(&1) || apis.contains(&2)));
                    serde_json::json!({
                        "script": script,
                        "apis": apis.iter().map(|i| FP_APIS[*i]).collect::<Vec<_>>(),
                        "likely": likely,
                    })
                })
                .collect(),
        )
    }
}

/// `{"mizu_fp": {items: [[script, api], ...]}}` from a page's fingerprinting defence.
pub fn on_fp_report(h: &mut Hot, key: ViewKey, value: &serde_json::Value) {
    let Some(items) = value["mizu_fp"]["items"].as_array() else { return };
    let report = h.fp_report.entry(key).or_default();
    for item in items.iter().take(100) {
        if let (Some(script), Some(api)) = (item[0].as_str(), item[1].as_str()) {
            report.add(script, api);
        }
    }
}

/// Procedural cosmetic filters, uBlock syntax as parsed by the engine: each filter is a chain of
/// operators (css-selector, has-text, matches-attr, matches-css[-before|-after], matches-path,
/// min-text-length, upward, xpath) and an optional action (remove, style, remove-attr,
/// remove-class). Re-applied as the page changes, at most every 250 ms.
const PROCEDURAL_SCRIPT: &str = r#"(()=>{const F=__MIZU_FILTERS__;
const re=(a)=>{const m=/^\/(.+)\/([a-z]*)$/.exec(a);if(m){try{return new RegExp(m[1],m[2]);}catch(e){return null;}}return null;};
const test=(a,s)=>{const r=re(a);return r?r.test(s):String(s).includes(a);};
const pair=(a)=>{const m=/^\s*("?)([^"=:]+)\1\s*[=:]\s*("?)(.*?)\3\s*$/.exec(a);return m?[m[2].trim(),m[4]]:[a.replace(/"/g,'').trim(),null];};
const css=(els,pseudo,a)=>{const[p,v]=pair(a);return els.filter(e=>{const s=getComputedStyle(e,pseudo).getPropertyValue(p);return v===null?!!s:test(v,s);});};
const ops={
'css-selector':(els,a,first)=>{if(first)return[...document.querySelectorAll(a)];const out=[];for(const e of els){try{out.push(...e.querySelectorAll(':scope '+a));}catch(x){}}return out;},
'has-text':(els,a)=>els.filter(e=>test(a,e.textContent||'')),
'matches-attr':(els,a)=>{const[n,v]=pair(a);const rn=re(n);return els.filter(e=>[...e.attributes].some(at=>(rn?rn.test(at.name):at.name===n)&&(v===null||test(v,at.value))));},
'matches-css':(els,a)=>css(els,null,a),
'matches-css-before':(els,a)=>css(els,'::before',a),
'matches-css-after':(els,a)=>css(els,'::after',a),
'matches-path':(els,a)=>test(a,location.pathname+location.search)?els:[],
'min-text-length':(els,a)=>els.filter(e=>(e.textContent||'').length>=Number(a)),
'upward':(els,a)=>{const n=Number(a);return els.map(e=>{if(n>0){let p=e;for(let i=0;i<n&&p;i++)p=p.parentElement;return p;}return e.parentElement&&e.parentElement.closest(a);}).filter(Boolean);},
'xpath':(els,a,first)=>{const out=[];for(const ctx of(first?[document]:els)){try{const r=document.evaluate(a,ctx,null,7,null);for(let i=0;i<r.snapshotLength;i++)if(r.snapshotItem(i).nodeType===1)out.push(r.snapshotItem(i));}catch(x){}}return out;}};
const act=(e,a)=>{if(!a){e.style.setProperty('display','none','important');return;}
if(a.type==='remove')e.remove();else if(a.type==='remove-attr')e.removeAttribute(a.arg);else if(a.type==='remove-class')e.classList.remove(a.arg);
else if(a.type==='style'){for(const d of String(a.arg).split(';')){const i=d.indexOf(':');if(i>0)e.style.setProperty(d.slice(0,i).trim(),d.slice(i+1).replace('!important','').trim(),'important');}}};
const run=()=>{for(const f of F){try{let els=[];let first=true;for(const op of f.selector){const fn=ops[op.type];if(!fn){els=[];break;}els=fn(els,op.arg,first);first=false;if(!els.length)break;}for(const e of new Set(els))act(e,f.action);}catch(x){}}};
let t=0;const later=()=>{if(t)return;t=setTimeout(()=>{t=0;run();},250);};
const start=()=>{run();new MutationObserver(later).observe(document.documentElement,{childList:true,subtree:true});};
if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',start,{once:true});else start();})();"#;

/// Generic element hiding: reports the classes and ids used on the page (new ones only, in
/// batches) and adds the CSS Mizu Shield sends back.
const GENERIC_SCRIPT: &str = r#"(()=>{const T='__MIZU_TOKEN__';const seenC=new Set(),seenI=new Set();let qc=[],qi=[],t=0;
const post=(m)=>{try{window.chrome.webview.postMessage(m);}catch(e){}};
let sheet=null,made=null,text='';window['__mizuCos_'+T]=(css)=>{if(!css)return;text+=css;if(made)return made.replaceSync(text);if(!sheet){sheet=document.createElement('style');sheet.setAttribute('data-mizu','shield-generic');(document.head||document.documentElement).appendChild(sheet);}sheet.textContent=text;
// A strict security policy refuses <style>: use a constructed stylesheet there.
if(!sheet.sheet)try{made=new CSSStyleSheet();made.replaceSync(text);document.adoptedStyleSheets=[...document.adoptedStyleSheets,made];}catch(e){}};
const flush=()=>{t=0;if(!qc.length&&!qi.length)return;post({mizu_cosmetic:{token:T,classes:qc.splice(0,1000),ids:qi.splice(0,1000)}});if(qc.length||qi.length)t=setTimeout(flush,60);};
const scan=(root)=>{const all=root.querySelectorAll?root.querySelectorAll('[class],[id]'):[];const add=(e)=>{if(e.id&&!seenI.has(e.id)){seenI.add(e.id);qi.push(e.id);}if(e.classList)for(const c of e.classList)if(!seenC.has(c)){seenC.add(c);qc.push(c);}};if(root.nodeType===1)add(root);for(const e of all)add(e);if((qc.length||qi.length)&&!t)t=setTimeout(flush,60);};
const start=()=>{scan(document.documentElement);new MutationObserver((ms)=>{for(const m of ms){for(const n of m.addedNodes)if(n.nodeType===1)scan(n);if(m.type==='attributes'&&m.target.nodeType===1)scan(m.target);}}).observe(document.documentElement,{childList:true,subtree:true,attributes:true,attributeFilter:['class','id']});};
if(document.documentElement)start();else document.addEventListener('DOMContentLoaded',start,{once:true});})();"#;

/// `{"mizu_cosmetic": {token, classes, ids}}` from a page: answer with generic hiding CSS.
pub fn on_cosmetic(key: ViewKey, value: &serde_json::Value) {
    let raw = &value["mizu_cosmetic"];
    let token = raw["token"].as_str().unwrap_or_default();
    let list = |k: &str| -> Vec<String> {
        raw[k].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).filter(|s| s.len() <= 200).take(1000).map(str::to_owned).collect()).unwrap_or_default()
    };
    let (classes, ids) = (list("classes"), list("ids"));
    let css = crate::hot::with(|h| {
        let (t, exceptions) = h.cosmetic_pages.get(&key)?;
        if t != token {
            return None;
        }
        Some(h.blocker.as_ref()?.generic_css(&classes, &ids, exceptions))
    })
    .flatten();
    if let Some(css) = css.filter(|c| !c.is_empty()) {
        if let Some(v) = crate::hot::view(key) {
            v.execute_script(&format!("try{{window['__mizuCos_{token}']({})}}catch(e){{}}", js_str(&css)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_report_keeps_known_apis_and_strips_queries() {
        let mut r = FpReport::default();
        r.add("https://cdn.example/fp.js?v=1#x", "canvas");
        r.add("https://cdn.example/fp.js", "webgl");
        r.add("https://cdn.example/fp.js", "nonsense");
        r.add("javascript:alert(1)", "screen");
        r.add("https://site.example/app.js", "screen");
        let j = r.to_json();
        let list = j.as_array().unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0]["script"], "https://cdn.example/fp.js");
        assert_eq!(list[0]["apis"], serde_json::json!(["canvas", "webgl"]));
        assert_eq!(list[0]["likely"], true);
        assert!(list.iter().any(|x| x["script"] == "" && x["likely"] == false));
    }

    #[test]
    fn fingerprint_report_is_bounded() {
        let mut r = FpReport::default();
        for i in 0..200 {
            r.add(&format!("https://t{i}.example/a.js"), "canvas");
        }
        assert_eq!(r.to_json().as_array().unwrap().len(), FP_MAX_SCRIPTS);
    }

    #[test]
    fn tokens_are_unique() {
        assert_ne!(random_token(), random_token());
        assert_eq!(random_token().len(), 32);
    }

    #[test]
    fn scripts_from_the_web_cannot_read_local_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("secret.user.js");
        std::fs::write(&file, "// ==UserScript==\n// @name x\n// ==/UserScript==").unwrap();
        let url = url::Url::from_file_path(&file).unwrap().to_string();
        assert!(fetch(&url, Origin::Web).is_err());
        assert!(fetch(&url.replace("file:", "FILE:"), Origin::Web).is_err());
        assert!(fetch_script_text(&url, Origin::Web).is_err());
        assert!(fetch(&url, Origin::Local).is_ok());
        let meta = ScriptMeta { requires: vec![url], ..ScriptMeta::default() };
        assert!(fetch_requires(&meta, Origin::Web).is_err());
        assert!(fetch_requires(&meta, Origin::Local).is_ok());
    }

    #[test]
    fn network_shares_are_never_opened() {
        for url in ["file://server/share/a.js", "file://///server/share/a.js", "file:////server/share/a.js", "file:///%5C%5Cserver/share/a.js"] {
            assert!(local_path(url).is_none(), "{url}");
        }
        assert!(local_path("file:///C:/scripts/a.js").is_some());
    }
}
