# Mizu security model

What Mizu protects, how, and what it sends over the network.

**In short**

- Pages run in Chromium's sandbox, isolated per site; Mizu never weakens it.
- Web pages cannot reach Mizu's own pages or commands; every message from a page needs a per-page secret token.
- Passwords and kept session cookies are encrypted with your Windows account (DPAPI).
- Updates are signed (ed25519) and checked twice before anything runs, and only after you agree.
- Fingerprinting defence and HTTPS-First are on by default.
- No telemetry. Crash reports stay on your PC.

**Contents:** [Reporting a vulnerability](#reporting-a-vulnerability) · [Principles](#principles) ·
[Processes and sandboxing](#processes-and-sandboxing) · [Trust levels](#trust-levels) · [Internal pages](#internal-pages) ·
[Messages from pages](#messages-from-pages) · [Network](#network) ·
[HTTPS-First](#https-first) · [Fingerprinting defence](#fingerprinting-defence) · [Permissions](#permissions) ·
[Pop-ups and external applications](#pop-ups-and-external-applications) · [Userscripts and extensions](#userscripts-and-extensions) ·
[Downloads](#downloads) · [Media players](#media-players) · [Local data](#local-data) · [Passwords](#passwords) ·
[Updates](#updates) · [Installer](#installer) · [Search suggestions](#search-suggestions) · [Telemetry](#telemetry)

## Reporting a vulnerability

Please report security issues **privately** through GitHub Security Advisories on the repository
(Security → Report a vulnerability), not in public issues. Include the Mizu version (`mizu://about`) and steps to
reproduce.

## Principles

- Use the engine's sandbox and site isolation. Never weaken them.
- Use no custom cryptography. TLS is done by the engine and by Windows (SChannel), passwords are encrypted by Windows
  DPAPI, and update signatures use `ed25519-dalek`.
- Web content is untrusted. Mizu's own UI is the only privileged web content, and it never loads anything from the network.
- Fail closed: unknown messages are dropped, unknown permissions are denied, invalid certificates are rejected.

## Processes and sandboxing

Pages run in Chromium renderer processes that are sandboxed and isolated per site. They are managed by the WebView2
runtime; Mizu does not change sandbox flags. The browser process (`mizu.exe`) runs as a normal user (`asInvoker`) and
executes no web content itself.

## Trust levels

| Surface | Content | May send |
|---|---|---|
| Chrome view (`mizu://chrome/`) | Embedded assets only | All UI commands |
| Flyout view (`mizu://flyout/`) | Embedded assets only | All UI commands |
| Internal pages (`mizu://settings/` …) | Embedded assets only | Data commands (not window/flyout/prompt commands) |
| Web pages | Anything | Only the userscript channel, authenticated by a per-page token |

The trust level is decided from the **view's role** (known to the browser) **and** the message's source URL reported
by the engine. A web page cannot claim to be the chrome.

## Internal pages

- They are served from assets compiled into the executable, so editing files on disk cannot change them.
- A strict CSP is applied: `script-src 'self'`, `connect-src 'none'`, `frame-ancestors 'none'`. Data from websites
  (titles, URLs) is inserted with `textContent` only, never parsed as HTML.
- **Navigation guard:** a tab may enter `mizu://` only if the browser itself started that navigation (address bar, menu),
  if it comes from another internal page, or if it is a back/forward or reload history navigation. Web pages cannot
  navigate to or frame internal pages. `mizu://chrome` and `mizu://flyout` can never be loaded in a tab.
- `mizu://` resources requested by web pages get a 403 response.
- Engine internals (`edge://`, `chrome://`) and unknown schemes are refused.

## Messages from pages

Web pages may talk to Mizu only through `chrome.webview.postMessage`, and only for a few features: media controls,
the password-save prompt, generic element hiding and userscript storage. Each feature gets a random token per page,
known only to the script Mizu injected; a message with a missing or wrong token is ignored. Even with a valid token a
page can only *report* (a playing track, a submitted login, the classes it uses) — it cannot run commands. What a
message is about comes from the address the engine gives for its sender, not from the message or the address bar, so a
login or a track cannot be reported in another site's name while pages change.

**Hide an element** uses a token that works once. The page may only name a CSS selector: anything that could be more than
that (a scriptlet, an exception, a second line) is refused, and the rule always applies to the site that sent it.

The fingerprinting report is the one message without a token, so a page can forge entries in it. It only fills the list in
the Shield panel: unknown kinds are dropped, query strings are cut off, and at most 60 scripts are kept per page.

## Network

- TLS 1.2/1.3 and certificate verification are handled by the engine. Certificate errors show the engine's error page
  with no "proceed anyway".
- Mizu's own downloads (filter lists, userscripts) use HTTPS only, through the Windows certificate store, with size
  limits. Downloaded filter lists are validated before replacing the previous copy.
- Userscripts requested over `http://` are upgraded to HTTPS.
- A file larger than its limit is an error; a cut-off file is never used.

## HTTPS-First

- A top-level `http://` address is opened over `https://` first. If that fails, Mizu shows a warning page; the
  unencrypted version opens only when the user chooses it there.
- The exception is kept until Mizu closes, or permanently with "Remember for this site". Settings → Privacy lists the
  permanent ones.
- Left alone: IP addresses, `localhost`, names without a dot, home-network names (`.local`, `.lan`, `.home.arpa` …) and
  addresses with an explicit port, because local services rarely have HTTPS.

## Fingerprinting defence

Sites can recognise a browser by how it draws, plays sound and describes its hardware. Mizu changes those answers:

| | Standard (default) | Strict |
|---|---|---|
| Canvas, WebGL, audio | slight noise | slight noise |
| Graphics card | the maker only | the same generic card for everyone |
| Processor, memory | rounded | fixed |
| Screen | real | a common size, without the taskbar |
| Battery, installed fonts API | hidden | hidden |

- The noise depends on a random secret made at every start and on the site in the address bar. One site sees steady
  values until Mizu restarts, two sites see different ones, and a tracker embedded in both cannot match them.
- **Limits.** The defence is a script in the page, not a change to the engine, so a determined site may notice it. The IP
  address, cookies of the site itself and signing in still identify you. It makes tracking harder; it is not anonymity.
- `mizu://fingerprint` compares the values with and without the defence.

## Permissions

Camera, microphone, location, notifications, clipboard reading and other powerful features are **asked** by default.
Decisions are stored only when the user ticks "Remember". Private windows keep decisions in memory only.
The engine is told not to persist permission decisions itself, so Mizu's list is the single source of truth.
Requests whose kind cannot be described accurately are denied.

## Pop-ups and external applications

Pop-ups without a user gesture are blocked. Links to external applications go through Mizu's own prompt, and schemes
that have been used for attacks (`ms-msdt:`, `search-ms:`, `ms-officecmd:`, `shell:` …) are refused. Before an
address is handed to Windows it is limited to 2048 characters and everything that is not a plain URL character is
percent-encoded, so it cannot add arguments to the other program's command line.

## Userscripts and extensions

- Userscripts run in the page's context, which is how Greasemonkey-style scripts work. Their `GM_*` functions live in a
  closure that page scripts cannot reach.
- Writes to a script's stored values go through `chrome.webview.postMessage`. Each message carries a random token that
  exists only inside the closure; the browser accepts writes only for (token, script) pairs it issued to that tab.
  Storage is capped at 4 MB per script.
- The install page shows the source, the sites the script runs on, unsupported APIs and a warning before installing.
- Userscript sources are fetched over HTTPS only. Links to GitHub, GitLab, Gist and similar hosts are rewritten to
  their raw-file addresses. Automatic updates use `@updateURL`/`@downloadURL`.
- A script from the web can never read a file from this PC, through `@require` or through an update. Only a script you
  installed from a local file may, and never from a network share.
- Extensions come from a file the user picks, or from the Chrome Web Store when the user presses "Add to Mizu" on a
  store page. CRX files are parsed and unpacked with zip-slip protection and a size limit, then copied into the
  profile. Private windows run without extensions.

## Downloads

Files are saved through the engine, so Windows Mark-of-the-Web and SmartScreen checks (when enabled) apply.
Mizu never opens a downloaded file automatically. Characters in a file name that are invisible or reverse the text around
them are replaced, so `photo` + a hidden mark + `gpj.exe` cannot look like a picture.

## Media players

"Open video in …" starts an installed player (VLC, mpv, PotPlayer, MPC) found in the usual install locations. Mizu
passes exactly one argument: an `http(s)` address without spaces or quotes. Nothing else from the page reaches the
command line, and it only happens when you pick the menu item.

## Local data

The profile lives under `%LOCALAPPDATA%`, which is protected by Windows user ACLs. The engine stores cookies
(encrypted with DPAPI by Chromium) in `engine\`.

- **Session cookies.** Chromium drops cookies without an expiry date on exit. When "Continue where I left off" is on,
  Mizu saves them to `session-cookies.bin`, encrypted with DPAPI, and adds them back before the first page loads. They
  are never saved from private windows.
- **Third-party cookies** are blocked by default with Chromium's own third-party cookie mode, so embedded frames get
  no cookies.
- **Links to other apps.** External schemes always go through Mizu's prompt. Schemes known to be abused
  (`ms-msdt:`, `search-ms:`, `ms-officecmd:`, `ms-cxh:`, `shell:`, `file:`, `javascript:`, `vbscript:`,
  `ms-appinstaller:`) are never opened. "Always allow" is stored per site and scheme, and never in private windows.

## Passwords

- Secrets are encrypted with `CryptProtectData` (DPAPI, bound to the Windows user) with additional entropy, and stored
  as blobs in `mizu.db`. Usernames and origins are not encrypted, so the list can be searched.
- The capture script runs in pages, but it can only *suggest* a login. The message must carry the per-page token, and
  nothing is stored until the user presses Save in Mizu's own prompt.
- Logins are offered only for the exact origin they were saved for, and are filled only when the user picks one.
- CSV export writes passwords in plain text, as every browser does. Mizu warns about this before exporting.
- The engine's own password saving is off, so there is only one password store.

## Updates

- The release manifest is signed with Kagi Studio's ed25519 key kept offline. Only the public key is in the binary.
- The installer URL must start with `https://github.com/senzukisu/mizu/releases/download/`, and its SHA-256 must match the
  signed manifest. Nothing runs before both checks pass.
- The installer waits in the profile folder and is checked once more right before it starts, with the file locked, so
  nothing can swap it in between.
- The update runs only after the user agrees ("Update now"), as the same user and without elevation.

## Installer

- The installer and Mizu load Windows libraries from the system folder only. A library planted next to them, for example in
  Downloads, is ignored.
- Setup never asks for elevation; a folder the user cannot write to is refused with an explanation.
- Uninstall deletes only `mizu.exe`, `uninstall.exe` and their temporary copies, then the folder if it is empty, so a
  folder chosen by mistake never loses other files. Browsing data is deleted only when the user ticks the option.

## Search suggestions

- With **Search suggestions** on, what you type in the address bar is sent to the selected search engine's
  suggestion service (and nowhere else), after a 120 ms pause in typing.
- Text that looks like an address is never sent, and private windows never send anything.
- Engines without a public suggestion service get no remote suggestions. Mizu never asks a different provider.
- History and bookmark suggestions are computed locally.

## Telemetry

None. Mizu's own crash reports (version and where it failed) are written to the `crashes` folder in Mizu's user data
and never sent. Crash dumps produced by the engine stay on the machine too (custom crash reporting is enabled, so
nothing is uploaded to Microsoft by Mizu's choice). Note that SmartScreen, when enabled, checks addresses with
Microsoft's service; the setting explains this.
