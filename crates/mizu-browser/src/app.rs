//! Browser state and lifecycle.

mod launch;
mod surfaces;

use crate::downloads::Downloads;
use crate::flyout::Flyout;
use crate::handler::Dispatcher;
use crate::hot::{self, Hot, Role};
use crate::queue::{self, Queued, WM_MIZU_PUMP, WM_MIZU_WORKER, WorkerResult, WorkerSender};
use crate::single_instance;
use crate::window::{self, BrowserWindow};
use crate::LaunchArgs;
use mizu_core::ids::{TabId, WindowId};
use mizu_core::paths::ProfilePaths;
use mizu_engine::{Engine, EngineOptions, ProfileKind, View, ViewConfig, ViewEvent, ViewKey};
use mizu_settings::Settings;
use mizu_storage::Storage;
use mizu_tabs::SessionSnapshot;
use mizu_ui::Event;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const TIMER_SESSION: usize = 1;
const TIMER_SLEEP: usize = 2;
const TIMER_STATS: usize = 3;
const TIMER_FLUSH: usize = 4;
const TIMER_REAP: usize = 5;
const TIMER_SHOW: usize = 6;
const TIMER_SCRIPTS: usize = 7;
const TIMER_SPARE: usize = 8;
const TIMER_UPDATE: usize = 9;
const TIMER_CLEANUP: usize = 10;
const TIMER_PINNED: usize = 11;

/// A permission prompt waiting for the user.
pub struct PendingPermission {
    pub window: WindowId,
    pub tab: TabId,
    pub origin: String,
    pub kind: mizu_privacy::PermissionKind,
    pub request: mizu_engine::PermissionRequest,
}

/// A userscript fetched and waiting for the user's confirmation on `mizu://scripts`.
pub struct PendingInstall {
    pub url: String,
    pub source: String,
    pub requires: String,
    pub meta: mizu_userscripts::ScriptMeta,
}

pub struct App {
    pub paths: ProfilePaths,
    pub settings: Settings,
    pub storage: Storage,
    pub engine: Rc<Engine>,
    pub handler: Rc<Dispatcher>,
    pub windows: Vec<BrowserWindow>,
    pub downloads: Downloads,
    /// The next window created is an app window (see `open_app_window`).
    pub next_window_app: bool,
    /// Startup windows held back while the welcome tour is open.
    pub pending_startup: Option<LaunchArgs>,
    /// What is playing where (the music button, its panel and the new tab card).
    pub media: crate::media::MediaHub,
    pub media_dirty: bool,
    pub worker: WorkerSender,
    worker_rx: Receiver<WorkerResult>,
    pub msg_hwnd: HWND,
    pub prompts: HashMap<u64, PendingPermission>,
    /// Permission answers that must not be persisted (private windows, "this time only").
    pub session_permissions: HashMap<(String, String), bool>,
    pub pending_install: Vec<PendingInstall>,
    /// Links from the last install request that could not be fetched (url, error).
    pub pending_failures: Vec<(String, String)>,
    pub update: crate::update::UpdateState,
    /// Version the user was already asked about this session ("Update now?").
    pub update_prompted: Option<String>,
    /// What the open confirmation flyout is asking.
    pub pending_confirm: Option<(WindowId, ConfirmKind)>,
    /// Login captured on a page, waiting for "Save password?".
    pub pending_password: Option<crate::passwords::PendingPassword>,
    /// Session cookies from the last session, applied before the first page loads.
    pub pending_session_cookies: Option<Vec<mizu_engine::CookieData>>,
    pub saving_session_cookies: bool,
    /// Link waiting for "Open <app>?": (uri, origin, scheme, private window).
    pub pending_external: Option<(String, String, String, bool)>,
    /// Tab that asked to install a userscript (shows the install page when fetched).
    pub script_install_tab: Option<ViewKey>,
    pub crashed_last_time: bool,
    pub previous_session: Option<SessionSnapshot>,
    pub session_dirty: bool,
    pub filters_updating: bool,
    pub startup_notice: Option<String>,
    /// A page context menu on screen: (window, the engine's menu, when it opened).
    pub page_menu: Option<(WindowId, mizu_engine::PageMenu, std::time::Instant)>,
    /// The fingerprinting script last registered in views (to notice changes).
    pub fp_base_last: Option<String>,
    /// Replies that complete asynchronously: (view key, request id).
    pub media_waiters: HashMap<u64, (ViewKey, u64)>,
    /// Cached bookmarks-bar items for the chrome state (None = needs reload).
    pub bookmarks_bar: Option<Vec<serde_json::Value>>,
    /// How many items "Other bookmarks" holds (cached with the bar).
    pub bookmarks_other: usize,
    /// Folder Ctrl+D saves to: "Other bookmarks" until another folder is picked in the
    /// "Bookmark added" panel. The bar only gets what you put there.
    pub last_bookmark_folder: i64,
    /// Last time download progress was pushed to the UI (progress events are throttled).
    last_downloads_push: std::time::Instant,
    pub quitting: bool,
    /// Whether profile-wide engine settings were applied (normal, private).
    pub profile_settings_applied: [bool; 2],
    /// Views waiting to be closed after their tab's close animation.
    dying: Vec<(std::time::Instant, View)>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` with the browser state; `None` if it is unavailable or already borrowed.
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| {
        let mut guard = a.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

fn engine_args(settings: &Settings) -> Vec<String> {
    let mut args = Vec::new();
    if !settings.performance.hardware_acceleration {
        args.push("--disable-gpu".into());
    }
    if settings.media.autoplay == mizu_settings::AutoplayPolicy::RequireInteraction {
        args.push("--autoplay-policy=document-user-activation-required".into());
    }
    if settings.privacy.block_third_party_cookies {
        // Chromium's own third-party cookie blocking (the "phase-out" mode): embedded
        // sites get no cookies, first-party sign-ins keep working.
        args.push("--test-third-party-cookie-phaseout".into());
    }
    if settings.labs.less_motion {
        args.push("--force-prefers-reduced-motion".into());
    }
    // Experimental engine features go into one --enable-features switch.
    let labs = &settings.labs;
    let features: Vec<&str> = [
        // Sites follow Mizu's theme: forced darkening only while the theme is dark.
        (labs.force_dark_pages && crate::theme::is_dark(settings), "WebContentsForceDark"),
        (labs.overlay_scrollbars, "OverlayScrollbar,msOverlayScrollbarWinStyle,msOverlayScrollbarWinStyleAnimation"),
        (labs.parallel_downloads, "ParallelDownloading"),
    ]
    .into_iter()
    .filter_map(|(on, f)| on.then_some(f))
    .collect();
    if !features.is_empty() {
        args.push(format!("--enable-features={}", features.join(",")));
    }
    args
}

fn create_message_window(paths: &ProfilePaths) -> HWND {
    // SAFETY: registering a class and creating a message-only window.
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let name = crate::win::wide(single_instance::MESSAGE_CLASS);
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(message_wndproc),
            hInstance: instance.into(),
            lpszClassName: windows_core::PCWSTR(name.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            &name,
            &crate::win::wide(&single_instance::message_window_title(paths)),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        )
        .unwrap_or_default()
    }
}

pub fn start(paths: ProfilePaths, args: LaunchArgs) -> Result<(), String> {
    paths.ensure().map_err(|e| format!("Could not create the profile folder:\n{e}"))?;

    let crashed_last_time = paths.crash_marker().exists();
    let _ = std::fs::write(paths.crash_marker(), std::process::id().to_string());

    let mut settings = mizu_settings::load(&paths.settings());
    settings.sanitize();
    let (storage, outcome) = Storage::open(&paths.database(), &paths.database_backup())
        .map_err(|e| format!("Could not open the profile database:\n{e}"))?;
    let startup_notice = match outcome {
        mizu_storage::OpenOutcome::Clean => None,
        mizu_storage::OpenOutcome::RestoredFromBackup { .. } => {
            Some("Your profile database was damaged and has been restored from the last backup.".to_owned())
        }
        mizu_storage::OpenOutcome::RecreatedEmpty { .. } => {
            Some("Your profile database was damaged and could not be restored; a new one was created.".to_owned())
        }
    };
    // A new version that failed to start was rolled back: say so, and don't offer it again.
    let startup_notice = match crate::update::take_failed_update() {
        Some(v) => {
            tracing::warn!(version = v, "the update failed to start and was rolled back");
            settings.general.skipped_update = v.clone();
            let _ = mizu_settings::save(&paths.settings(), &settings);
            Some(format!("Mizu {v} did not start, so Mizu went back to {}. Your tabs and data are safe.", mizu_core::VERSION))
        }
        None => startup_notice,
    };
    let _ = storage.mark_stale_downloads_interrupted();
    let previous_session = storage.load_session::<SessionSnapshot>().ok().flatten();

    let msg_hwnd = create_message_window(&paths);
    queue::set_target(msg_hwnd);
    let (worker, worker_rx) = queue::worker_channel();

    let engine = Engine::create(&EngineOptions {
        user_data_dir: paths.engine_data(),
        language: match settings.general.language.as_str() {
            "ru" => "ru-RU".into(),
            "en" => "en-US".into(),
            _ => String::new(),
        },
        browser_args: engine_args(&settings),
        extensions: settings.advanced.extensions,
        internal_scheme: mizu_core::internal::SCHEME.into(),
    })
    .map_err(|e| {
        format!(
            "{e}\n\nMizu uses the Microsoft Edge WebView2 Runtime, which is part of Windows 11 and most \
             Windows 10 installations. You can install it from https://developer.microsoft.com/microsoft-edge/webview2/"
        )
    })?;
    tracing::info!(engine = engine.version(), "engine ready");

    // Shield counters kept on this device (older files hold only the lifetime total).
    let stats: mizu_privacy::BlockStats = std::fs::read_to_string(paths.root.join("stats.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();

    hot::install(Hot {
        roles: HashMap::new(),
        views: HashMap::new(),
        private: Default::default(),
        top_urls: HashMap::new(),
        internal_allowed: Default::default(),
        blocker: None,
        content_blocking: settings.privacy.content_blocking,
        allowlist: settings.privacy.allowlist.iter().map(|h| crate::shield::normalize_host(h)).collect(),
        global_privacy_control: settings.privacy.global_privacy_control,
        theme_attrs: crate::theme::html_attrs(&settings),
        document_exceptions: Default::default(),
        page_blocked: HashMap::new(),
        stats,
        stats_dirty: false,
        scripts: mizu_userscripts::ScriptStore::open(&paths.root.join("scripts")),
        gm_tokens: HashMap::new(),
        nav_ids: HashMap::new(),
        strip_tracking: settings.privacy.strip_tracking,
        stripped: HashMap::new(),
        pick_tokens: HashMap::new(),
        nav_started: HashMap::new(),
        pw_tokens: HashMap::new(),
        media_tokens: HashMap::new(),
        cosmetic_pages: HashMap::new(),
        https_first: settings.privacy.https_first,
        http_allowed: settings.privacy.http_allowed.iter().map(|h| crate::https::site(h)).collect(),
        https_pending: HashMap::new(),
        fingerprinting: settings.privacy.fingerprinting != "off",
        fp_strict: settings.privacy.fingerprinting == "strict",
        fp_report: HashMap::new(),
        fp_exceptions: settings.privacy.fingerprint_exceptions.iter().map(|h| crate::https::site(h)).collect(),
        fp_secret: u32::from_str_radix(&crate::scripts::random_token()[..8], 16).unwrap_or(0x5eed) | 1,
        site_volumes: settings.media.site_volumes.iter().map(|(k, v)| (k.clone(), *v)).collect(),
        media_hub: settings.media.media_hub,
        media_player: crate::players::chosen(&settings.media.player),
        mizu_page_menu: settings.appearance.mizu_page_menu,
        ui_ru: crate::theme::ui_language(&settings) == "ru",
        password_capture: settings.privacy.password_manager,
        pip_button: settings.media.pip_button,
        pip_config: crate::scripts::pip_config(&settings.media),
        page_tweaks: crate::scripts::PageTweaks::new(&settings),
        bindings: crate::shortcuts::Bindings::build(&settings.shortcuts),
        capturing_keys: Default::default(),
    });

    window::register_class();
    crate::flyout::register_class();

    let downloads = Downloads::load(&storage);
    let app = App {
        paths,
        settings,
        storage,
        engine: Rc::new(engine),
        handler: Rc::new(Dispatcher),
        windows: Vec::new(),
        downloads,
        next_window_app: false,
        pending_startup: None,
        media: Default::default(),
        media_dirty: false,
        worker,
        worker_rx,
        msg_hwnd,
        prompts: HashMap::new(),
        session_permissions: HashMap::new(),
        pending_install: Vec::new(),
        pending_failures: Vec::new(),
        pending_password: None,
        pending_session_cookies: None,
        saving_session_cookies: false,
        pending_external: None,
        update: crate::update::UpdateState::Idle,
        update_prompted: None,
        pending_confirm: None,
        script_install_tab: None,
        crashed_last_time,
        previous_session,
        session_dirty: false,
        filters_updating: true,
        startup_notice,
        page_menu: None,
        fp_base_last: None,
        media_waiters: HashMap::new(),
        bookmarks_bar: None,
        bookmarks_other: 0,
        last_bookmark_folder: mizu_storage::OTHER_BOOKMARKS_ID,
        last_downloads_push: std::time::Instant::now(),
        quitting: false,
        profile_settings_applied: [false; 2],
        dying: Vec::new(),
    };
    APP.with(|a| *a.borrow_mut() = Some(app));

    with(|app| {
        crate::shield::rebuild(&app.paths, &app.settings.privacy, app.worker.clone(), true, false);
        app.load_session_cookies();
        app.open_initial_windows(&args);
        // SAFETY: timers on our message window.
        unsafe {
            SetTimer(Some(app.msg_hwnd), TIMER_SESSION, 3_000, None);
            SetTimer(Some(app.msg_hwnd), TIMER_SLEEP, 60_000, None);
            SetTimer(Some(app.msg_hwnd), TIMER_STATS, 15_000, None);
            SetTimer(Some(app.msg_hwnd), TIMER_SCRIPTS, 60_000, None);
            // Soon after start, so a new version is offered when Mizu is opened.
            SetTimer(Some(app.msg_hwnd), TIMER_UPDATE, 12_000, None);
            // Cookie cleanup a minute after start (when pages have settled), then daily.
            SetTimer(Some(app.msg_hwnd), TIMER_CLEANUP, 60_000, None);
            // Pinned tabs start loading in the background once the first page has had time.
            SetTimer(Some(app.msg_hwnd), TIMER_PINNED, 3_000, None);
        }
    });
    Ok(())
}

/// Set by "Restart Mizu" in Settings: start a new instance once this one has exited.
pub static RELAUNCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn shutdown() {
    let app = APP.with(|a| a.borrow_mut().take());
    if let Some(mut app) = app {
        let waiter = app.engine.exit_waiter();
        app.reap_views(true);
        app.save_stats();
        app.clear_on_exit();
        if let Err(e) = mizu_settings::save(&app.paths.settings(), &app.settings) {
            tracing::warn!(error = %e, "could not save settings");
        }
        let _ = std::fs::remove_file(app.paths.crash_marker());
        drop(app);
        // Let the engine flush cookies and site storage before the process ends.
        if let Some(w) = waiter {
            // A restart waits longer: the next start must not meet this engine still running.
            let restarting = RELAUNCH.load(std::sync::atomic::Ordering::SeqCst);
            let clean = w.wait(std::time::Duration::from_secs(if restarting { 15 } else { 4 }));
            tracing::info!(clean, "engine shut down");
        }
    }
}

extern "system" fn message_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MIZU_PUMP => {
            pump();
            LRESULT(0)
        }
        WM_MIZU_WORKER => {
            let results: Vec<WorkerResult> = with(|a| a.worker_rx.try_iter().collect()).unwrap_or_default();
            for r in results {
                queue::with_app(move |a| a.on_worker_result(r));
            }
            LRESULT(0)
        }
        WM_TIMER => {
            let id = wparam.0;
            queue::with_app(move |a| a.on_timer(id));
            LRESULT(0)
        }
        WM_COPYDATA => {
            // SAFETY: lparam points to a COPYDATASTRUCT for the duration of this message.
            let cds = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            if cds.dwData == single_instance::COPYDATA_LAUNCH && !cds.lpData.is_null() && cds.cbData < 1 << 20 {
                // SAFETY: the sender guarantees cbData bytes at lpData during SendMessage.
                let data = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
                if let Some(args) = single_instance::decode(data) {
                    queue::with_app(move |a| a.on_forwarded_launch(args));
                }
            }
            LRESULT(1)
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Processes queued engine events and UI messages with exclusive access to the state.
fn pump() {
    while let Some(item) = queue::pop() {
        match item {
            Queued::Outside(f) => f(),
            other => {
                // Everything here runs on the UI thread, which also answers every network
                // request of every tab: long work shows up as slow page loads.
                let label = other.label();
                let started = std::time::Instant::now();
                let handled = with(|app| app.handle(other)).is_some();
                let ms = started.elapsed().as_millis();
                if ms >= 50 {
                    tracing::warn!(item = %label, ms, "slow UI-thread work");
                }
                if !handled {
                    tracing::debug!("queued item dropped: state unavailable");
                }
            }
        }
    }
    with(App::flush);
}

impl App {
    pub fn window(&self, id: WindowId) -> Option<&BrowserWindow> {
        self.windows.iter().find(|w| w.id == id)
    }

    pub fn window_mut(&mut self, id: WindowId) -> Option<&mut BrowserWindow> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    /// The window that should receive new tabs from outside (last active normal window).
    pub fn main_window(&self, private: bool) -> Option<WindowId> {
        self.windows.iter().rev().find(|w| w.private == private && !w.closing && !w.app).map(|w| w.id)
    }

    /// Opens a single page in its own window without tabs or toolbar (the welcome tour).
    pub fn open_app_window(&mut self, url: &str) -> WindowId {
        self.next_window_app = true;
        self.new_window(false, Some(vec![url.to_owned()]))
    }

    pub fn storage_for(&self, private: bool) -> Option<&Storage> {
        (!private).then_some(&self.storage)
    }

    fn handle(&mut self, item: Queued) {
        match item {
            Queued::View(key, event) => self.on_view_event(key, event),
            Queued::Message { key, source, json } => crate::commands::on_message(self, key, &source, &json),
            Queued::NewWindow(key, req) => self.on_new_window_request(key, req),
            Queued::Permission(key, req) => self.on_permission_request(key, req),
            Queued::ExternalUri { key, uri, origin } => self.on_external_uri(key, uri, origin),
            Queued::Download(key, dl) => self.on_download_starting(key, dl),
            Queued::DownloadUpdate(id, info) => {
                let private = self.downloads.get(id).is_some_and(|d| d.private);
                let storage = if private { None } else { Some(&self.storage) };
                self.downloads.update(id, info, storage);
            }
            Queued::Shortcut(key, s) => self.on_shortcut(key, s),
            Queued::InstallScript { key, url } => self.begin_script_install(key, url),
            Queued::ShowBlocked { key, url } => {
                let target = format!("mizu://blocked/?url={}", url::form_urlencoded::byte_serialize(url.as_bytes()).collect::<String>());
                if let Some(view) = hot::view(key) {
                    hot::allow_internal(key);
                    view.navigate(&target);
                }
            }
            Queued::WithApp(f) => f(self),
            Queued::Outside(_) => unreachable!("handled by pump"),
        }
    }

    /// Pushes coalesced state to UI surfaces.
    fn flush(&mut self) {
        // Fallback for TIMER_SHOW: WM_TIMER is only generated when the queue is empty, so a
        // busy start must not be able to keep the window hidden.
        for w in &mut self.windows {
            if !w.shown && w.created_at.elapsed() > std::time::Duration::from_millis(2500) {
                w.reveal();
            }
        }
        // A page menu whose panel was closed some other way (a click elsewhere) is dismissed.
        if let Some((wid, _, at)) = &self.page_menu {
            let shown = self.windows.iter().any(|w| w.id == *wid && w.flyout.kind == Some(mizu_ui::protocol::FlyoutKind::PageMenu));
            if !shown && at.elapsed() > std::time::Duration::from_millis(400) {
                self.page_menu = None;
            }
        }
        for w in &mut self.windows {
            let open = w.flyout.kind == Some(mizu_ui::protocol::FlyoutKind::Menu);
            if open != w.menu_open {
                w.menu_open = open;
                w.state_dirty = true;
            }
        }
        let stats_dirty = hot::with(|h| std::mem::take(&mut h.stats_dirty)).unwrap_or(false);
        if stats_dirty {
            for w in &mut self.windows {
                w.state_dirty = true;
            }
        }
        // Progress events arrive many times per second per download; ~4 UI updates per second
        // are enough. State changes (finished, paused, failed) are pushed immediately.
        let throttled = !self.downloads.urgent
            && self.last_downloads_push.elapsed() < std::time::Duration::from_millis(250);
        if self.downloads.dirty && throttled {
            // Make sure the final progress reaches the UI even if no further event arrives.
            // SAFETY: one-shot timer on our message window.
            unsafe {
                SetTimer(Some(self.msg_hwnd), TIMER_FLUSH, 260, None);
            }
        }
        if self.downloads.dirty && !throttled {
            self.downloads.dirty = false;
            self.downloads.urgent = false;
            self.last_downloads_push = std::time::Instant::now();
            // A normal window never lists what a private one downloads.
            let normal_ev = Event::Downloads { items: self.downloads.to_json(false) }.to_json();
            let private_ev = self.windows.iter().any(|w| w.private).then(|| Event::Downloads { items: self.downloads.to_json(true) }.to_json());
            for w in &mut self.windows {
                w.state_dirty = true;
                if w.flyout.is_open(mizu_ui::protocol::FlyoutKind::Downloads) {
                    if let Some(v) = &w.flyout.view {
                        v.post_json(private_ev.as_ref().filter(|_| w.private).unwrap_or(&normal_ev));
                    }
                }
            }
            crate::internal::broadcast_to_pages(self, "downloads", &normal_ev);
        }
        // Media hub: drop tabs that are gone, then refresh buttons, open panels and new tabs.
        let before = self.media.items.len();
        self.media.items.retain(|k, _| matches!(hot::role(*k), Some(hot::Role::Tab { .. })));
        if self.media.items.len() != before {
            self.media_dirty = true;
        }
        if self.media_dirty {
            self.media_dirty = false;
            for w in &mut self.windows {
                w.state_dirty = true;
                if w.flyout.is_open(mizu_ui::protocol::FlyoutKind::Media) {
                    if let Some(v) = &w.flyout.view {
                        v.post_json(&Event::Media { items: self.media.to_json(w.private) }.to_json());
                    }
                }
            }
            let ev = Event::Media { items: self.media.to_json(false) }.to_json();
            crate::internal::broadcast_to_pages(self, "newtab", &ev);
        }
        let dirty: Vec<WindowId> = self.windows.iter().filter(|w| w.state_dirty).map(|w| w.id).collect();
        for id in dirty {
            self.push_window_state(id);
        }
    }

    pub fn on_worker_result(&mut self, result: WorkerResult) {
        match result {
            WorkerResult::BlockerReady(blocker, generation) => {
                if crate::shield::is_current(generation) {
                    hot::with(|h| h.blocker = Some(blocker));
                    tracing::info!("content blocker active");
                }
            }
            WorkerResult::FiltersUpdated => {
                self.filters_updating = false;
                crate::internal::broadcast_to_pages(self, "shield", r#"{"type":"toast","message":"Filter lists updated"}"#);
            }
            WorkerResult::ScriptsFetched { key, items, failures } => self.finish_scripts_fetched(key, items, failures),
            WorkerResult::ScriptUpdates { updated, checked, failed, reply } => {
                self.finish_script_updates(updated, checked, failed, reply);
            }
            WorkerResult::ExtensionDownloaded { key, rid, result } => {
                crate::extensions::finish_store_install(self, key, rid, result);
            }
            WorkerResult::Update { result, reply } => self.finish_update_check(result, reply),
            WorkerResult::UpdateProgress(version, received, total) => {
                if matches!(self.update, crate::update::UpdateState::Checking | crate::update::UpdateState::Downloading { .. }) {
                    self.update = crate::update::UpdateState::Downloading { version, notes: String::new(), received, total };
                    for w in &mut self.windows {
                        w.state_dirty = true;
                    }
                }
            }
            WorkerResult::SearchSuggestions { window, query, items } => self.merge_search_suggestions(window, &query, items),
            WorkerResult::Reply { key, rid, value } => crate::commands::reply(key, rid, value),
            WorkerResult::MediaReport(report, token) => {
                if let Some((key, rid)) = self.media_waiters.remove(&token) {
                    crate::commands::reply(key, rid, serde_json::to_value(&*report).unwrap_or_default());
                }
            }
        }
    }

    /// Starts loading the next pinned tab that has no page yet (normal windows only). Returns
    /// whether one was started.
    fn load_next_pinned_tab(&mut self) -> bool {
        if !self.settings.performance.load_pinned_tabs {
            return false;
        }
        let next = self.windows.iter().filter(|w| !w.private && !w.app && !w.closing).find_map(|w| {
            w.strip
                .tabs()
                .iter()
                .take_while(|t| t.pinned)
                .find(|t| w.tabs.get(&t.id).is_some_and(|s| s.view.is_none() && !s.creating))
                .map(|t| (w.id, t.id))
        });
        match next {
            Some((window, tab)) => {
                self.ensure_view(window, tab);
                true
            }
            None => false,
        }
    }

    fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_SESSION if self.session_dirty => {
                self.session_dirty = false;
                self.save_session();
            }
            TIMER_SLEEP => self.sleep_background_tabs(),
            TIMER_STATS => self.save_stats(),
            TIMER_REAP => self.reap_views(false),
            TIMER_SCRIPTS => {
                // First run shortly after start, then every 30 minutes; each script is
                // checked at most once a day.
                // SAFETY: re-arming our own timer.
                unsafe {
                    SetTimer(Some(self.msg_hwnd), TIMER_SCRIPTS, 30 * 60 * 1000, None);
                }
                if self.settings.advanced.userscript_auto_update {
                    self.check_script_updates(false, None);
                }
            }
            TIMER_PINNED => {
                // One pinned tab per tick, so start-up stays smooth; stop when none is left.
                if !self.load_next_pinned_tab() {
                    // SAFETY: stopping our own timer.
                    unsafe {
                        let _ = KillTimer(Some(self.msg_hwnd), TIMER_PINNED);
                    }
                } else {
                    // SAFETY: re-arming our own timer.
                    unsafe {
                        SetTimer(Some(self.msg_hwnd), TIMER_PINNED, 1_200, None);
                    }
                }
            }
            TIMER_CLEANUP => {
                // SAFETY: re-arming our own timer.
                unsafe {
                    SetTimer(Some(self.msg_hwnd), TIMER_CLEANUP, 24 * 3600 * 1000, None);
                }
                self.run_cookie_cleanup();
            }
            TIMER_UPDATE => {
                // First check 90 s after start, then every 6 hours (a check is cheap: two
                // small signed files); the installer is only downloaded when newer.
                // SAFETY: re-arming our own timer.
                unsafe {
                    SetTimer(Some(self.msg_hwnd), TIMER_UPDATE, 6 * 3600 * 1000, None);
                }
                if self.settings.general.auto_update {
                    self.check_for_update(None);
                }
            }
            TIMER_SPARE => {
                // SAFETY: stopping our own one-shot timer.
                unsafe {
                    let _ = KillTimer(Some(self.msg_hwnd), TIMER_SPARE);
                }
                let ids: Vec<WindowId> = self.windows.iter().map(|w| w.id).collect();
                for id in ids {
                    self.ensure_spare(id);
                }
            }
            TIMER_SHOW => {
                // SAFETY: stopping our own one-shot timer.
                unsafe {
                    let _ = KillTimer(Some(self.msg_hwnd), TIMER_SHOW);
                }
                for w in &mut self.windows {
                    w.reveal();
                }
            }
            TIMER_FLUSH => {
                // SAFETY: stopping our own one-shot timer.
                unsafe {
                    let _ = KillTimer(Some(self.msg_hwnd), TIMER_FLUSH);
                }
                self.downloads.urgent = true;
            }
            _ => {}
        }
    }

    fn save_stats(&self) {
        let json = hot::with(|h| {
            h.stats.trim();
            serde_json::to_string(&h.stats).unwrap_or_default()
        })
        .unwrap_or_default();
        if json.is_empty() {
            return;
        }
        let tmp = self.paths.root.join("stats.json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, self.paths.root.join("stats.json"));
        }
    }

    pub fn on_view_event(&mut self, key: ViewKey, event: ViewEvent) {
        match hot::role(key) {
            Some(Role::Tab { window, tab }) => self.on_tab_event(window, tab, event),
            Some(Role::Chrome(id)) => {
                if let ViewEvent::ProcessFailed { .. } = event {
                    tracing::error!("browser UI process failed, reloading");
                    if let Some(c) = self.window(id).and_then(|w| w.chrome.clone()) {
                        c.navigate("mizu://chrome/");
                    }
                }
            }
            Some(Role::Flyout(id)) => {
                if let ViewEvent::ProcessFailed { .. } = event {
                    if let Some(v) = self.window(id).and_then(|w| w.flyout.view.clone()) {
                        v.navigate("mizu://flyout/");
                    }
                }
            }
            None => {}
        }
    }

    /// Creates the spare view of a window soon (after the current work settles).
    pub fn schedule_spare(&self) {
        // SAFETY: one-shot timer on our message window.
        unsafe {
            SetTimer(Some(self.msg_hwnd), TIMER_SPARE, 700, None);
        }
    }

    /// Queues a view to be closed shortly (after UI animations), off the interaction path.
    pub fn retire_view(&mut self, view: View) {
        self.dying.push((std::time::Instant::now(), view));
        // SAFETY: timer on our message window.
        unsafe {
            SetTimer(Some(self.msg_hwnd), TIMER_REAP, 350, None);
        }
    }

    fn reap_views(&mut self, all: bool) {
        let cutoff = std::time::Duration::from_millis(300);
        let (ready, waiting): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.dying).into_iter().partition(|(t, _)| all || t.elapsed() >= cutoff);
        self.dying = waiting;
        for (_, v) in ready {
            v.close();
        }
        if self.dying.is_empty() {
            // SAFETY: stopping our own timer.
            unsafe {
                let _ = KillTimer(Some(self.msg_hwnd), TIMER_REAP);
            }
        }
    }

    fn clear_on_exit(&mut self) {
        let c = self.settings.privacy.clear_on_exit;
        if c.history {
            let _ = self.storage.clear_history(mizu_storage::TimeRange::All);
        }
        if c.downloads {
            let _ = self.storage.clear_download_history();
        }
        // Cookies/cache/site storage are cleared by the engine at the next start, because the
        // engine is already shutting down here (see on startup in tabs::apply_view_settings).
        if c.cookies || c.cache || c.site_storage {
            let _ = std::fs::write(self.paths.root.join("clear-on-start"), b"1");
        }
    }
}

/// What a confirmation flyout is asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmKind {
    CloseWindow,
    /// "Mizu X is ready. Update now?" (installs and restarts).
    InstallUpdate,
    /// Portable copy: "Mizu X is available" (opens the releases page).
    DownloadUpdate,
    /// "Open Steam?" for a link to another application (`App::pending_external`).
    OpenExternal,
}
