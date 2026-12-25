<p align="center">
  <img src="assets/icons/mizu.png" width="96" alt="Mizu logo">
</p>

<h1 align="center">Mizu</h1>
<p align="center"><b>A new way to browse.</b><br>A fast, privacy-focused browser for Windows, written in Rust by <b>Kagi Studio</b>.</p>

<p align="center">
  <a href="https://github.com/senzukisu/mizu/releases/latest"><b>⬇ Download</b></a> ·
  <a href="docs/GUIDE.md">User guide</a> ·
  <a href="CHANGELOG.md">What's new</a> ·
  <a href="ROADMAP.md">Roadmap</a> ·
  <a href="https://senzukisu.github.io/mizu/">Website</a> ·
  <a href="docs/ru/README.md">По-русски</a>
</p>

<p align="center">
  <img src="docs/screenshots/new-tab.png" width="860" alt="Mizu with its new tab page">
</p>

*水 (mizu) is Japanese for "water": clear, calm, and quick to take the shape of what you need.*

<p align="center">
  <a href="https://cdn.jsdelivr.net/gh/senzukisu/mizu@main/docs/media/mizu-promo.mp4"><img src="docs/media/mizu-promo.webp" width="860" alt="Mizu promo: a snowy lake, ads melting into snow, tabs growing into a tree"></a><br>
  <a href="https://cdn.jsdelivr.net/gh/senzukisu/mizu@main/docs/media/mizu-promo.mp4"><b>▶ Watch the promo with sound (53 s)</b></a>
</p>

## Install in a minute

1. Download **`MizuSetup-0.4.4.exe`** from the [latest release](https://github.com/senzukisu/mizu/releases/latest).
2. Run it and press **Install**. No administrator rights are needed.
3. The welcome tour lets you import from your old browser and make Mizu the default — or skip both and do it later in
   Settings → General.

**Needs:** Windows 10 1809+ or Windows 11 (x64) and the
[Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/), already present on
Windows 11 and most Windows 10 PCs. A **portable** zip is on the same page (no auto-updates).
**Uninstall:** Windows Settings → Apps → Installed apps → Mizu; your browsing data stays unless you tick the option.

## Why Mizu

- **Stays fast with many tabs.** Pages are drawn inside Mizu's own window, so a busy page never freezes the interface.
  Background tabs sleep; unload them by hand when you like.
- **Blocks ads and trackers out of the box.** Mizu Shield understands uBlock Origin filter lists — network rules,
  scriptlets, generic and procedural element hiding. One click turns it off for a site.
- **Makes you harder to track.** Fingerprinting defence gives every site slightly different values, third-party cookies
  are blocked, and addresses open over HTTPS first.
- **Keeps your data with you.** No telemetry. Passwords are encrypted with your Windows account; private windows leave
  nothing behind; crash reports stay on your PC.
- **Shapes itself to you.** Tabs on top or on the side, tree tabs, groups, spaces, split view; palettes and any accent
  colour; your own shortcuts; userscripts and Chrome extensions.
- **Easy on the eyes.** Sites follow the browser's dark theme, and `/darksite` darkens the ones that have none.

## What's inside

| | |
|---|---|
| **Tabs** | Top strip or sidebar with pinned sites · tree tabs · groups · spaces · split view · sleeping and unloaded tabs · sessions restored after restarts and crashes |
| **Address bar** | Suggestions from history, bookmarks and open tabs · `@keyword` engines · calculator and unit conversion · quick commands with `/` · find on page |
| **Privacy** | Mizu Shield · click an element to hide it · links without tracking parameters · fingerprinting defence (Standard or Strict) with a report of the scripts that try · HTTPS-First · third-party cookies blocked · per-site settings (cookies, "Keep me signed in", permissions, zoom) · automatic cookie cleanup · Global Privacy Control |
| **Passwords** | Save after sign-in, fill from the address bar, CSV import/export |
| **Music and video** | Media panel for every playing tab · per-site volume · media keys · picture in picture · open in VLC / mpv / PotPlayer / MPC |
| **New tab** | Search with suggestions · your own tiles and folders · 13 backgrounds or your picture · clock, now playing, recent tabs, notes |
| **Moving in** | Import from Chrome, Edge, Brave, Vivaldi, Opera or Firefox |
| **Add-ons** | Tampermonkey-style userscripts · Chrome Web Store extensions (Manifest V3) |
| **Engine and updates** | Microsoft Edge WebView2 (current Chromium, H.264/AAC/AV1, hardware decoding) · signed automatic updates that ask first · English and Russian |

<p align="center">
  <img src="docs/screenshots/vertical-tabs.png" width="860" alt="Vertical tabs with a one-row toolbar">
</p>
<p align="center">
  <img src="docs/screenshots/commands.png" width="860" alt="Quick commands: type / and pick one">
</p>
<p align="center">
  <img src="docs/screenshots/about.png" width="425" alt="About Mizu">
  <img src="docs/screenshots/settings.png" width="425" alt="Experimental features in Settings">
</p>

## Questions and answers

**Is it free?** Yes. Mizu is free and open source (MPL-2.0).

**Does it work with my sites?** Pages are drawn by the same Chromium engine as in Microsoft Edge. If a site misbehaves,
click the shield and turn Shield off for that site; more fixes are in
[Troubleshooting](docs/GUIDE.md#troubleshooting).

**Can I bring my bookmarks and passwords?** Bookmarks, history and search engines: Settings → General → Import.
Passwords: export a CSV file from the old browser and import it in Mizu Passwords.

**What does Mizu send?** Only what a feature needs: filter list, script and update checks, and search suggestions if you
turn them on. The full list is in [the guide](docs/GUIDE.md#what-mizu-sends).

**Does it make me anonymous?** No. Sites still see your IP address and know you once you sign in.

## Good to know

- Windows only for now. Android is planned for 0.4.5, Linux, macOS and iOS for 0.7 ([roadmap](ROADMAP.md)).
- Extensions must be Chromium Manifest V3. They have no toolbar buttons yet, so their pages open in a tab. Firefox
  add-ons are not supported.
- Screen reader support is limited until Mizu provides its own accessibility tree (planned for 0.6).
- Restored tabs keep their address but not their back/forward history.

## Documentation

**Using Mizu**

- [User guide](docs/GUIDE.md) — quick start, "how do I…", every feature, shortcuts, troubleshooting
- [What's new](CHANGELOG.md) · [Roadmap](ROADMAP.md)
- [Security and privacy](docs/SECURITY.md) — what Mizu protects and what it sends
- [Video and codecs](docs/CODECS.md)

**Working on Mizu**

- [Development](docs/DEVELOPMENT.md) — build, run, add features, release
- [Architecture](docs/ARCHITECTURE.md) — how the pieces fit
- [Testing](docs/TESTING.md) — automated tests and the release checklist

All documents are also [in Russian](docs/ru/README.md).

## Build from source

Rust 1.85+ (MSVC) and Visual Studio Build Tools (C++ workload, Windows SDK):

```bash
git clone https://github.com/senzukisu/mizu.git
```

```bash
cd mizu
```

```bash
cargo run --release
```

Details in [DEVELOPMENT](docs/DEVELOPMENT.md).

## Feedback

Found a bug or have an idea? [Open an issue](https://github.com/senzukisu/mizu/issues). Security problems: please
report privately, see [SECURITY](docs/SECURITY.md#reporting-a-vulnerability).

## License

[Mozilla Public License 2.0](LICENSE). Content blocking uses adblock-rust and adblock-resources by Brave Software
(MPL-2.0). Filter lists are downloaded from their maintainers and keep their own licenses. Mizu is not affiliated with
uBlock Origin, Tampermonkey, Microsoft, Google or Brave.

© Kagi Studio
