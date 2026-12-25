//! Browser extensions through the engine's extension API (Chromium MV3 extensions such as
//! uBlock Origin Lite). Extensions are installed into the normal profile only; private windows
//! run without them.
//!
//! Installation accepts an unpacked folder, a `.zip` or a `.crx` (CRX3) file. The files are
//! copied into `<profile>/extensions/` first, so the extension keeps working if the original is
//! deleted.

use crate::app::App;
use crate::commands::{reply, reply_err};
use crate::queue;
use mizu_core::ids::WindowId;
use mizu_engine::{View, ViewKey};
use serde_json::{Value, json};
use std::io::Read;
use std::path::{Path, PathBuf};

type CmdResult = Result<Option<Value>, String>;

/// Any live view of the normal profile (the extension API is per profile).
fn profile_view(app: &App) -> Option<View> {
    app.windows
        .iter()
        .filter(|w| !w.private)
        .flat_map(|w| w.tabs.values())
        .find_map(|t| t.view.clone())
}

fn require_view(app: &App) -> Result<View, String> {
    if !app.settings.advanced.extensions {
        return Err("Extensions are disabled in Settings → Advanced.".into());
    }
    profile_view(app).ok_or_else(|| "Open a normal (non-private) window first.".into())
}

pub fn list(app: &mut App, key: ViewKey, rid: Option<u64>) -> CmdResult {
    let view = require_view(app)?;
    let root = app.paths.extensions();
    view.list_extensions(move |exts| {
        let items: Vec<Value> = exts
            .into_iter()
            .map(|e| {
                let manifest = find_installed_manifest(&root, &e.name);
                json!({
                    "id": e.id,
                    "name": e.name,
                    "enabled": e.enabled,
                    "version": manifest.as_ref().and_then(|m| m["version"].as_str().map(str::to_owned)),
                    "has_options": manifest.as_ref().is_some_and(|m| options_page(m).is_some()),
                })
            })
            .collect();
        if let Some(rid) = rid {
            reply(key, rid, Value::Array(items));
        }
    });
    Ok(None)
}

pub fn install(app: &mut App, window: WindowId, key: ViewKey, rid: Option<u64>) -> CmdResult {
    require_view(app)?;
    let owner = app.window(window).map(|w| w.hwnd).unwrap_or_default();
    let dest_root = app.paths.extensions();
    queue::outside(move || {
        let picked = crate::dialogs::pick_file(owner, "Install extension (.zip, .crx or manifest.json)", "Extensions", "*.zip;*.crx;manifest.json");
        let Some(picked) = picked else {
            if let Some(rid) = rid {
                reply(key, rid, Value::Null);
            }
            return;
        };
        let prepared = prepare(Path::new(&picked), &dest_root);
        queue::with_app(move |app| {
            let folder = match prepared {
                Ok(f) => f,
                Err(e) => {
                    if let Some(rid) = rid {
                        reply_err(key, rid, e);
                    }
                    return;
                }
            };
            let Some(view) = profile_view(app) else { return };
            let folder_str = folder.to_string_lossy().into_owned();
            view.add_extension(&folder_str, move |res| match res {
                Ok(info) => {
                    tracing::info!(name = info.name, "extension installed");
                    if let Some(rid) = rid {
                        reply(key, rid, json!({ "id": info.id, "name": info.name }));
                    }
                }
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&folder);
                    if let Some(rid) = rid {
                        reply_err(key, rid, format!("The engine rejected the extension: {e}"));
                    }
                }
            });
        });
    });
    Ok(None)
}

// ───────────────────────── Web stores ─────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    Chrome,
    Edge,
}

fn is_extension_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// Recognises store detail pages (and bare extension ids) and returns the store and id.
pub fn parse_store_url(input: &str) -> Option<(Store, String)> {
    let input = input.trim();
    if is_extension_id(input) {
        return Some((Store::Chrome, input.to_owned()));
    }
    let url = url::Url::parse(input).ok()?;
    let host = url.host_str()?;
    let store = match host {
        "chromewebstore.google.com" | "chrome.google.com" => Store::Chrome,
        "microsoftedge.microsoft.com" => Store::Edge,
        _ => return None,
    };
    let segments: Vec<&str> = url.path_segments()?.collect();
    let detail = segments.iter().position(|s| *s == "detail")?;
    segments[detail + 1..].iter().find(|s| is_extension_id(s)).map(|id| (store, (*id).to_owned()))
}

/// Official update-service URL that redirects to the extension's signed CRX package.
fn crx_url(store: Store, id: &str) -> String {
    match store {
        Store::Chrome => {
            let engine = mizu_engine::browser_version().unwrap_or_else(|| "130.0.0.0".into());
            let version: String = engine.split(' ').next().unwrap_or("130.0.0.0").to_owned();
            format!(
                "https://clients2.google.com/service/update2/crx?response=redirect&prodversion={version}&acceptformat=crx2,crx3&x=id%3D{id}%26uc"
            )
        }
        Store::Edge => format!(
            "https://edge.microsoft.com/extensionwebstorestorebase/v1/crx?response=redirect&x=id%3D{id}%26installsource%3Dondemand%26uc"
        ),
    }
}

pub fn install_from_store(app: &mut App, key: ViewKey, rid: Option<u64>, input: &str) -> CmdResult {
    require_view(app)?;
    let (store, id) = parse_store_url(input)
        .ok_or("Paste the address of an extension page on the Chrome Web Store or Microsoft Edge Add-ons.")?;
    tracing::info!(?store, id, "downloading extension from store");
    let sender = app.worker.clone();
    let url = crx_url(store, &id);
    std::thread::spawn(move || {
        const LIMIT: u64 = 200 * 1024 * 1024;
        let result = mizu_privacy::fetch_https_bytes(&url, LIMIT).map_err(|e| e.to_string()).and_then(|b| {
            if b.starts_with(b"Cr24") || b.starts_with(b"PK") {
                Ok(b)
            } else {
                Err("The store did not return an extension package (it may be unavailable in your region or not a Chromium extension).".into())
            }
        });
        sender.send(crate::queue::WorkerResult::ExtensionDownloaded { key, rid, result });
    });
    Ok(None)
}

pub fn finish_store_install(app: &mut App, key: ViewKey, rid: Option<u64>, result: Result<Vec<u8>, String>) {
    let fail = |msg: String| {
        if let Some(rid) = rid {
            reply_err(key, rid, msg);
        }
    };
    let bytes = match result {
        Ok(b) => b,
        Err(e) => return fail(e),
    };
    let folder = match prepare_archive(&bytes, &app.paths.extensions()) {
        Ok(f) => f,
        Err(e) => return fail(e),
    };
    let Some(view) = profile_view(app) else { return fail("Open a normal window first.".into()) };
    let folder_str = folder.to_string_lossy().into_owned();
    view.add_extension(&folder_str, move |res| match res {
        Ok(info) => {
            tracing::info!(name = info.name, "extension installed from store");
            if let Some(rid) = rid {
                reply(key, rid, json!({ "id": info.id, "name": info.name }));
            }
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&folder);
            if let Some(rid) = rid {
                reply_err(key, rid, format!("The engine could not install this extension: {e}. Manifest V2 extensions are no longer supported by Chromium."));
            }
        }
    });
}

pub fn toggle(app: &mut App, key: ViewKey, rid: Option<u64>, id: String, enabled: bool) -> CmdResult {
    let view = require_view(app)?;
    view.enable_extension(&id, enabled, move |ok| {
        if let Some(rid) = rid {
            reply(key, rid, json!({ "ok": ok }));
        }
    });
    Ok(None)
}

pub fn remove(app: &mut App, key: ViewKey, rid: Option<u64>, id: String) -> CmdResult {
    let view = require_view(app)?;
    view.remove_extension(&id, move |ok| {
        if let Some(rid) = rid {
            reply(key, rid, json!({ "ok": ok }));
        }
    });
    Ok(None)
}

/// Opens the extension's options page (or its popup page) in a tab.
pub fn open(app: &mut App, window: WindowId, id: String) -> CmdResult {
    let view = require_view(app)?;
    let root = app.paths.extensions();
    let id_for_url = id.clone();
    view.list_extensions(move |exts| {
        let Some(ext) = exts.into_iter().find(|e| e.id == id) else { return };
        let page = find_installed_manifest(&root, &ext.name)
            .and_then(|m| options_page(&m))
            .unwrap_or_else(|| "options.html".into());
        let url = format!("chrome-extension://{id_for_url}/{}", page.trim_start_matches('/'));
        queue::with_app(move |a| {
            a.open_tab(window, url, crate::tabs::OpenOptions::foreground());
        });
    });
    Ok(Some(Value::Null))
}

fn options_page(manifest: &Value) -> Option<String> {
    manifest["options_ui"]["page"]
        .as_str()
        .or_else(|| manifest["options_page"].as_str())
        .or_else(|| manifest["action"]["default_popup"].as_str())
        .or_else(|| manifest["browser_action"]["default_popup"].as_str())
        .map(str::to_owned)
}

/// Finds the copied manifest of an installed extension by its display name.
fn find_installed_manifest(root: &Path, name: &str) -> Option<Value> {
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        let m = read_manifest(&entry.path().join("manifest.json"));
        if let Some(m) = m {
            if m["name"].as_str() == Some(name) || resolve_name(&entry.path(), &m).as_deref() == Some(name) {
                return Some(m);
            }
        }
    }
    None
}

fn read_manifest(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// Resolves `__MSG_name__` names through `_locales/<default_locale>/messages.json`.
fn resolve_name(dir: &Path, manifest: &Value) -> Option<String> {
    let raw = manifest["name"].as_str()?;
    let key = raw.strip_prefix("__MSG_")?.strip_suffix("__")?;
    let locale = manifest["default_locale"].as_str().unwrap_or("en");
    let msgs = read_manifest(&dir.join("_locales").join(locale).join("messages.json"))?;
    msgs.as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, v)| v["message"].as_str().map(str::to_owned))
}

/// Copies or unpacks the chosen extension into the profile and returns the folder.
fn prepare(picked: &Path, dest_root: &Path) -> Result<PathBuf, String> {
    let name = picked.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if name == "manifest.json" {
        let dest = new_dest(dest_root)?;
        let src = picked.parent().ok_or("invalid path")?;
        return finish_prepare(copy_dir(src, &dest, 0), dest);
    }
    let bytes = std::fs::read(picked).map_err(|e| e.to_string())?;
    prepare_archive(&bytes, dest_root)
}

fn new_dest(dest_root: &Path) -> Result<PathBuf, String> {
    let stamp = format!("{:x}", mizu_storage::now_ms());
    let dest = dest_root.join(format!("ext-{stamp}"));
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Unpacks a `.crx` (detected by its magic) or `.zip` archive into the profile.
fn prepare_archive(bytes: &[u8], dest_root: &Path) -> Result<PathBuf, String> {
    let dest = new_dest(dest_root)?;
    let zip = if bytes.starts_with(b"Cr24") { strip_crx_header(bytes)? } else { bytes };
    let root = finish_prepare(unzip(zip, &dest), dest)?;
    // Store packages keep their key in the CRX header, not in manifest.json. Without it an
    // unpacked extension's id comes from its folder, so a reinstall or update became a "new"
    // extension and lost its settings. With the key the id is stable (and equals Chrome's).
    if let Some(key) = crx3_public_key(bytes) {
        add_manifest_key(&root, &key);
    }
    Ok(root)
}

fn add_manifest_key(root: &Path, public_key: &[u8]) {
    use base64::Engine as _;
    let path = root.join("manifest.json");
    let Some(mut manifest) = read_manifest(&path) else { return };
    if manifest.get("key").is_some() {
        return;
    }
    manifest["key"] = Value::String(base64::engine::general_purpose::STANDARD.encode(public_key));
    if let Ok(text) = serde_json::to_string_pretty(&manifest) {
        let _ = std::fs::write(&path, text);
    }
}

/// Reads one protobuf varint.
fn varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let b = *buf.get(*pos)?;
        *pos += 1;
        v |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Length-delimited fields of a protobuf message: (field number, bytes).
fn proto_fields(buf: &[u8]) -> Vec<(u64, &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < buf.len() {
        let Some(tag) = varint(buf, &mut pos) else { break };
        match tag & 7 {
            0 => {
                if varint(buf, &mut pos).is_none() {
                    break;
                }
            }
            2 => {
                let Some(len) = varint(buf, &mut pos) else { break };
                let end = usize::try_from(len).ok().and_then(|l| pos.checked_add(l));
                let Some((end, data)) = end.and_then(|e| Some((e, buf.get(pos..e)?))) else { break };
                out.push((tag >> 3, data));
                pos = end;
            }
            5 => pos += 4,
            1 => pos += 8,
            _ => break,
        }
    }
    out
}

/// The developer's public key from a CRX3 header: the RSA key whose hash is the extension id
/// (`CrxFileHeader.sha256_with_rsa[*].public_key` matched against `signed_header_data.crx_id`).
fn crx3_public_key(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 12 || &bytes[..4] != b"Cr24" || u32::from_le_bytes(bytes[4..8].try_into().ok()?) != 3 {
        return None;
    }
    let len = u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize;
    let header = bytes.get(12..len.checked_add(12)?)?;
    let fields = proto_fields(header);
    let crx_id: Option<Vec<u8>> = fields
        .iter()
        .filter(|(f, _)| *f == 10000)
        .flat_map(|(_, d)| proto_fields(d))
        .find(|(f, _)| *f == 1)
        .map(|(_, d)| d.to_vec());
    let keys: Vec<Vec<u8>> = fields
        .iter()
        .filter(|(f, _)| *f == 2)
        .filter_map(|(_, d)| proto_fields(d).into_iter().find(|(f, _)| *f == 1).map(|(_, k)| k.to_vec()))
        .collect();
    let id_of = |key: &[u8]| -> Vec<u8> {
        let hex = mizu_update::sha256_hex(key);
        (0..16).filter_map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect()
    };
    match crx_id {
        Some(id) => keys.into_iter().find(|k| id_of(k) == id),
        None => keys.into_iter().next(),
    }
}

fn finish_prepare(result: Result<(), String>, dest: PathBuf) -> Result<PathBuf, String> {
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&dest);
        return Err(e);
    }
    // Some archives contain a single top-level folder.
    let root = if dest.join("manifest.json").exists() {
        dest
    } else {
        let mut dirs = std::fs::read_dir(&dest).map_err(|e| e.to_string())?.flatten().filter(|e| e.path().is_dir());
        match (dirs.next(), dirs.next()) {
            (Some(only), None) if only.path().join("manifest.json").exists() => only.path(),
            _ => {
                let _ = std::fs::remove_dir_all(&dest);
                return Err("No manifest.json found in the extension.".into());
            }
        }
    };
    let manifest = read_manifest(&root.join("manifest.json")).ok_or("manifest.json is not valid JSON")?;
    if manifest["manifest_version"].as_i64() == Some(2) {
        tracing::warn!("installing a Manifest V2 extension; the engine may refuse it");
    }
    Ok(root)
}

/// CRX3: "Cr24" | version u32 | header_size u32 | header | zip.
fn strip_crx_header(bytes: &[u8]) -> Result<&[u8], String> {
    if bytes.len() < 12 || &bytes[..4] != b"Cr24" {
        return Err("Not a CRX file".into());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().map_err(|_| "bad header")?);
    let header_len = u32::from_le_bytes(bytes[8..12].try_into().map_err(|_| "bad header")?) as usize;
    let start = match version {
        3 => header_len.checked_add(12),
        2 => {
            // CRX2: key_len at 8, sig_len at 12.
            let sig = u32::from_le_bytes(bytes.get(12..16).ok_or("bad header")?.try_into().map_err(|_| "bad header")?) as usize;
            header_len.checked_add(sig).and_then(|n| n.checked_add(16))
        }
        _ => return Err(format!("Unsupported CRX version {version}")),
    };
    start.and_then(|s| bytes.get(s..)).ok_or_else(|| "Truncated CRX file".into())
}

fn unzip(bytes: &[u8], dest: &Path) -> Result<(), String> {
    const LIMIT: u64 = 300 * 1024 * 1024;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("Invalid archive: {e}"))?;
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        // `enclosed_name` rejects absolute paths and `..` (zip-slip).
        let Some(rel) = file.enclosed_name() else { continue };
        let out = dest.join(rel);
        if file.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut buf = Vec::new();
        (&mut file).take(LIMIT - total).read_to_end(&mut buf).map_err(|e| e.to_string())?;
        total += buf.len() as u64;
        if total >= LIMIT {
            return Err("Extension archive is too large".into());
        }
        std::fs::write(&out, buf).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn copy_dir(src: &Path, dest: &Path, depth: usize) -> Result<(), String> {
    if depth > 16 {
        return Err("Extension folder is nested too deeply".into());
    }
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        let to = dest.join(entry.file_name());
        if ty.is_symlink() {
            continue;
        } else if ty.is_dir() {
            copy_dir(&entry.path(), &to, depth + 1)?;
        } else {
            std::fs::copy(entry.path(), &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_developer_key_in_a_crx3_header() {
        fn field(n: u64, data: &[u8]) -> Vec<u8> {
            let mut out = Vec::new();
            let mut tag = n << 3 | 2;
            loop {
                let b = (tag & 0x7f) as u8;
                tag >>= 7;
                if tag == 0 {
                    out.push(b);
                    break;
                }
                out.push(b | 0x80);
            }
            out.push(data.len() as u8);
            out.extend_from_slice(data);
            out
        }
        let dev_key = b"developer-public-key".to_vec();
        let store_key = b"store-public-key".to_vec();
        let hex = mizu_update::sha256_hex(&dev_key);
        let id: Vec<u8> = (0..16).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
        let mut header = field(2, &field(1, &store_key));
        header.extend(field(2, &field(1, &dev_key)));
        header.extend(field(10000, &field(1, &id)));
        let mut crx = b"Cr24".to_vec();
        crx.extend(3u32.to_le_bytes());
        crx.extend((header.len() as u32).to_le_bytes());
        crx.extend(&header);
        crx.extend(b"PK");
        assert_eq!(crx3_public_key(&crx), Some(dev_key));
    }

    #[test]
    fn crx_header() {
        let mut crx = b"Cr24".to_vec();
        crx.extend(3u32.to_le_bytes());
        crx.extend(2u32.to_le_bytes());
        crx.extend([0xAA, 0xBB]);
        crx.extend(b"PK");
        assert_eq!(strip_crx_header(&crx).unwrap(), b"PK");
        assert!(strip_crx_header(b"PK\x03\x04").is_err());
        // Lengths taken from a crafted file must not overflow.
        assert!(proto_fields(&[0x12, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01, 0]).is_empty());
        let mut bad = b"Cr24".to_vec();
        bad.extend(3u32.to_le_bytes());
        bad.extend(u32::MAX.to_le_bytes());
        assert!(strip_crx_header(&bad).is_err() && crx3_public_key(&bad).is_none());
    }

    /// `MIZU_TEST_CRX=<path to a .crx> cargo test -p mizu-browser crx_unpacks -- --ignored`
    #[test]
    #[ignore = "needs a real CRX file"]
    fn crx_unpacks() {
        let path = std::env::var("MIZU_TEST_CRX").expect("set MIZU_TEST_CRX");
        let bytes = std::fs::read(path).unwrap();
        let dir = std::env::temp_dir().join(format!("mizu-crx-{}", std::process::id()));
        let root = prepare_archive(&bytes, &dir).unwrap();
        let manifest = read_manifest(&root.join("manifest.json")).unwrap();
        assert!(manifest["manifest_version"].as_i64().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_store_urls() {
        let id = "ddkjiahejlhfcafbddmgiahcphecmpfh";
        assert_eq!(
            parse_store_url(&format!("https://chromewebstore.google.com/detail/ublock-origin-lite/{id}")),
            Some((Store::Chrome, id.into()))
        );
        assert_eq!(
            parse_store_url(&format!("https://chrome.google.com/webstore/detail/x/{id}?hl=en")),
            Some((Store::Chrome, id.into()))
        );
        let edge = "cimighlppcgcoapaliogpjjdehbnofhn";
        assert_eq!(
            parse_store_url(&format!("https://microsoftedge.microsoft.com/addons/detail/ublock-origin-lite/{edge}")),
            Some((Store::Edge, edge.into()))
        );
        assert_eq!(parse_store_url(id), Some((Store::Chrome, id.into())));
        assert_eq!(parse_store_url("https://evil.example/detail/x/ddkjiahejlhfcafbddmgiahcphecmpfh"), None);
    }

    #[test]
    fn options_page_lookup() {
        let m = json!({"options_ui": {"page": "dashboard.html"}});
        assert_eq!(options_page(&m).as_deref(), Some("dashboard.html"));
        let m = json!({"action": {"default_popup": "popup.html"}});
        assert_eq!(options_page(&m).as_deref(), Some("popup.html"));
    }
}
