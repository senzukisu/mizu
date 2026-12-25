# Developing Mizu

How to build Mizu, change it safely and send your change. For how the parts fit together see
[ARCHITECTURE](ARCHITECTURE.md); for tests see [TESTING](TESTING.md).

**Contents:** [Cheat sheet](#cheat-sheet) · [Set up](#set-up) · [Run](#run) · [Where things live](#where-things-live) ·
[Recipes](#recipes) · [Code standards](#code-standards) · [Before a commit](#before-a-commit) ·
[Sending a change](#sending-a-change) · [Building the installer](#building-the-installer) · [Releases](#releases)

---

## Cheat sheet

| Task | Command |
|---|---|
| Build / run (debug) | `cargo build` / `cargo run` |
| Run with a throwaway profile | `MIZU_USER_DATA="$TEMP/mizu-dev" MIZU_LOG=mizu=debug cargo run` |
| Open a URL in the running copy | `cargo run -- https://example.com` |
| Build next to a running copy | `CARGO_TARGET_DIR=target/alt cargo run` |
| Check one interface script | `node --check assets/ui/pages/settings.js` |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Test | `cargo test --workspace` |
| Optimised build | `cargo build --release -p mizu-browser` → `target/release/mizu.exe` |
| Free disk space | `cargo clean` (a debug build is ~6 GB, release ~2 GB) |

---

## Set up

- Windows 10/11 x64.
- Rust stable ≥ 1.85, toolchain `x86_64-pc-windows-msvc`.
- Visual Studio Build Tools → "Desktop development with C++" (MSVC and the Windows SDK; `rc.exe` builds the icon and
  manifest).
- Microsoft Edge WebView2 Runtime (already on Windows 11).
- Node.js — to check the syntax of interface scripts.
- Git for Windows — its Git Bash runs the commands below.

---

## Run

- **Never use your real profile while developing.** `MIZU_USER_DATA` points Mizu at another folder; delete it to start
  fresh.
- **Logs:** `<user data>/logs/mizu.YYYY-MM-DD.log`. `MIZU_LOG=mizu=debug` adds detail. The log warns about
  `slow UI-thread work` (over 50 ms) and `slow page load` (over 8 s).
- **Second launch** forwards its URLs to the running instance of the same profile.
- **Cargo can't replace a running `mizu.exe`.** Close it, or build into another folder with `CARGO_TARGET_DIR`.
- **DevTools for Mizu's own interface:** in debug builds, right-click the toolbar or a panel → Inspect.
- **Handy URL hooks** for looking at a state without clicking: `mizu://settings/#q=cookies`,
  `mizu://newtab/#customize`, `mizu://newtab/#folder=<id>`, `mizu://welcome/#2`.

---

## Where things live

| You want to change… | Look in |
|---|---|
| tab order, pinning, groups, spaces, tree tabs | `crates/mizu-tabs` (pure logic, unit tested) |
| starting up, opening windows | `crates/mizu-browser/src/app/launch.rs` |
| toolbar, sidebar and panel views; focus, theme, closing | `crates/mizu-browser/src/app/surfaces.rs` |
| windows, layout, split view | `crates/mizu-browser/src/window.rs` |
| opening/closing/activating tabs, tab events | `crates/mizu-browser/src/tabs.rs` |
| commands from the toolbar and panels | `crates/mizu-browser/src/commands.rs` |
| what those commands do (open, copy, new tab…) | `crates/mizu-browser/src/actions.rs` |
| quick commands (`/dark`) | the table in `crates/mizu-browser/src/quick.rs` |
| data shown in panels and menus | `crates/mizu-browser/src/flyout_data.rs` |
| data for Mizu's pages (`mizu://…`) | `crates/mizu-browser/src/internal.rs` |
| settings and their defaults | `crates/mizu-settings/src/schema.rs` |
| history, bookmarks, shortcuts tiles, import | `crates/mizu-storage` |
| content blocking | `crates/mizu-privacy` + `crates/mizu-browser/src/scripts.rs` (in-page parts) |
| anything WebView2 / COM | `crates/mizu-engine` (the only crate that touches it) |
| the toolbar, tab strip, sidebar | `assets/ui/chrome/` |
| menus and panels | `assets/ui/flyout/` |
| Mizu's pages | `assets/ui/pages/` (`page.html`, `.js` and `.css`) |
| colours, fonts, translations, icons | `assets/ui/shared/` (`tokens.css`, `i18n.js`, `icons.js`) |

---

## Recipes

### Add a command (interface → browser)

1. Add a variant to `Command` in `crates/mizu-ui/src/protocol.rs` (serde: `{"cmd":"snake_case_name", …}`). Use
   `#[serde(default)]` for optional fields so older callers keep working.
2. If only the toolbar or panels may send it, list it in `Command::is_chrome_only`.
3. Handle it in `commands.rs` (`handle`) or, for page data, in `internal.rs` (`handle_data`).
4. Call it from JS: `mizu.send('name', {…})`, or `await mizu.request('name', {…})` when you need an answer.

### Add a page (`mizu://something`)

1. Add a variant to `InternalPage` in `crates/mizu-core/src/internal.rs` (host and title).
2. Create `something.html`, `something.js` and, if it needs its own styles, `something.css` in `assets/ui/pages/`.
   Register them in `surface()` in `crates/mizu-ui/src/assets.rs`.
3. Use the shared files (`/_/tokens.css`, `/_/pages.css`, `/_/bridge.js`, `/_/i18n.js`, `/_/icons.js`).

### Add a quick command

Add a line to `COMMANDS` in `quick.rs` (name, icon, title, words in English and Russian it can be found by) and a branch in
`run`. Then add the Russian title to `i18n.js`.

### Add a setting

1. Add the field and its default to the right struct in `crates/mizu-settings/src/schema.rs`; clamp or reset bad
   values in `sanitize`.
2. Show it in `assets/ui/pages/settings.js` (`toggle`, `setting`, `seg`, `select` helpers); `save()` persists.
3. If running code needs it on the UI thread hot path, copy it into `hot::Hot` where settings are applied
   (`app.rs`).

### Add interface text

- Write it in English in the code.
- Add the Russian line to the dictionary in `assets/ui/shared/i18n.js`. Text with numbers or names goes into
  `PATTERNS` as a regular expression.
- Mark website data (titles, addresses) with `translate="no"`.
- Keep dictionary keys unique: of two equal keys the later one silently wins.

### Styles

What several pages share is in `shared/pages.css`; everything else belongs to the page's own file.

Use the variables from `shared/tokens.css` (`--surface`, `--ink-2`, `--accent`, `--r-md` …), never fixed colours, so
every palette and the dark theme keep working. Never use `innerHTML` with data; build elements with `h()` from
`bridge.js`.

---

## Code standards

- `cargo fmt`; clippy with no warnings.
- `Result` and `?`. `unwrap()`/`expect()` only in tests or on real invariants, with a comment.
- Every `unsafe` block has a `// SAFETY:` comment.
- New dependencies need a reason in the PR: what it replaces, licence, maintenance.
- Keep files focused; split modules past ~600–700 lines.
- Occasionally remove dead code (`cargo clippy -- -W dead_code`) and unused dependencies (`cargo machete`).

---

## Before a commit

```bash
find assets/ui -name '*.js' -print0 | xargs -0 -n1 node --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

The first command checks the syntax of every interface script. CI runs all three on every push
(`.github/workflows/ci.yml`). Commit only when all three pass.

No tool catches this one, so check it by eye: shared and page scripts live in one global scope. A top-level name declared
in both (`const list` in `shared/` and in `pages/`) throws, and the page stays blank. Open the page you changed once.

---

## Sending a change

1. For anything large, open an [issue](https://github.com/senzukisu/mizu/issues) first, so the work is not wasted.
2. Fork the repository and create a branch.
3. Make one change per pull request. Say what it does and how you checked it; add a screenshot if the interface changed.
4. Update the documents it affects, in English and in Russian (`docs/ru/`). If you don't know one of the languages, say so
   in the pull request.

Security problems go through a [private report](SECURITY.md#reporting-a-vulnerability), not a pull request.

---

## Building the installer

The installer carries the browser inside, so build the browser first and point `MIZU_SETUP_PAYLOAD` at it:

```bash
cargo build --release -p mizu-browser
```

```bash
MIZU_SETUP_PAYLOAD="$(cygpath -w "$PWD/target/release/mizu.exe")" cargo build --release -p mizu-setup
```

The result is `target/release/MizuSetup.exe`. It works like the official one but is not an official release.

---

## Releases

Kagi Studio builds and signs releases; the release tools and the signing key are not in this repository. Each release
`vX.Y.Z` has four files:

| File | What it is |
|---|---|
| `MizuSetup-X.Y.Z.exe` | the installer |
| `Mizu-X.Y.Z-portable-x64.zip` | the portable copy |
| `mizu-update.json` | the update manifest: version, installer address and SHA-256 |
| `mizu-update.json.sig` | its ed25519 signature |

Installed copies read the manifest from `releases/latest/download/` and accept it only if the signature matches
`RELEASE_PUBLIC_KEY` in `crates/mizu-update/src/lib.rs`. If you distribute your own build, put your own key and update
address there.
