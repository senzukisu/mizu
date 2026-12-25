use crate::search::{SearchEngine, builtin_search_engines};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    pub general: GeneralSettings,
    pub appearance: AppearanceSettings,
    pub search: SearchSettings,
    pub privacy: PrivacySettings,
    pub security: SecuritySettings,
    pub downloads: DownloadSettings,
    pub tabs: TabSettings,
    pub performance: PerformanceSettings,
    pub media: MediaSettings,
    pub advanced: AdvancedSettings,
    /// Experimental features: off by default, may change or go away.
    pub labs: LabsSettings,
    /// Customised keyboard shortcuts: action id → combos ("Ctrl+Shift+T"). Missing = default.
    pub shortcuts: std::collections::BTreeMap<String, Vec<String>>,
}

impl Settings {
    /// Replaces values that are invalid (hand-edited files, old versions) with defaults.
    pub fn sanitize(&mut self) {
        if !is_hex_color(&self.appearance.accent) {
            self.appearance.accent = AppearanceSettings::default().accent;
        }
        self.tabs.sleep_after_minutes = self.tabs.sleep_after_minutes.clamp(1, 24 * 60);
        self.appearance.zoom_percent = self.appearance.zoom_percent.clamp(25, 500);
        self.search.custom_engines.retain(SearchEngine::is_valid);
        if self.search.find_engine(&self.search.engine).is_none() {
            self.search.engine = SearchSettings::default().engine;
        }
        self.appearance.sidebar_width = self.appearance.sidebar_width.clamp(160, 520);
        if !["standard", "strict", "off"].contains(&self.privacy.fingerprinting.as_str()) {
            self.privacy.fingerprinting = "standard".into();
        }
        if !["stable", "beta"].contains(&self.general.update_channel.as_str()) {
            self.general.update_channel = "stable".into();
        }
        if !["top", "side"].contains(&self.appearance.tab_layout.as_str()) {
            self.appearance.tab_layout = "top".into();
        }
        if !["auto", "en", "ru"].contains(&self.general.language.as_str()) {
            self.general.language = "auto".into();
        }
        let home = self.general.home_page.trim();
        let home_ok = ["https://", "http://", "mizu://"]
            .iter()
            .any(|p| home.starts_with(p));
        if !home_ok {
            self.general.home_page = GeneralSettings::default().home_page;
        }
        // Built-in lists that were retired drop out of saved settings too.
        let builtin = builtin_filter_lists();
        self.privacy.filter_lists.retain(|l| {
            if l.builtin {
                builtin.iter().any(|b| b.id == l.id)
            } else {
                l.url.starts_with("https://")
            }
        });
        for list in builtin {
            if !self.privacy.filter_lists.iter().any(|l| l.id == list.id) {
                self.privacy.filter_lists.push(list);
            }
        }
    }
}

fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

// ───────────────────────────── General ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupBehavior {
    NewTab,
    RestoreSession,
    HomePage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    /// Interface language: "auto" (follow Windows), "en" or "ru".
    pub language: String,
    /// New windows open maximized.
    pub start_maximized: bool,
    /// Check for new Mizu versions once a day and download them in the background.
    pub auto_update: bool,
    pub startup: StartupBehavior,
    pub home_page: String,
    /// Offer to restore tabs after Mizu was not shut down cleanly.
    pub restore_after_crash: bool,
    pub confirm_close_multiple_tabs: bool,
    /// The welcome tour last completed (0 = never). Shown again when WELCOME_VERSION grows.
    pub welcome_version: u32,
    /// "stable" or "beta" (beta also offers test versions before they are released).
    pub update_channel: String,
    /// A version that failed to start after updating; it is not offered again.
    pub skipped_update: String,
    /// Open "What's new" once after each update.
    pub whats_new: bool,
    /// The version Mizu last started as (to notice updates).
    pub seen_version: String,
}

/// Bump to show the welcome tour once more to everyone (0.3.0 introduced it).
pub const WELCOME_VERSION: u32 = 3;

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            start_maximized: true,
            auto_update: true,
            startup: StartupBehavior::RestoreSession,
            home_page: "mizu://newtab/".into(),
            restore_after_crash: true,
            confirm_close_multiple_tabs: true,
            welcome_version: 0,
            update_channel: "stable".into(),
            skipped_update: String::new(),
            whats_new: true,
            seen_version: String::new(),
        }
    }
}

// ───────────────────────────── Appearance ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
    System,
}

/// Named colour palettes. Each one is a complete set of surface/ink tokens in `mizu-ui`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Palette {
    /// Cool water blues – the signature look.
    Mizu,
    /// Warm paper neutrals.
    Washi,
    /// Soft green tea.
    Matcha,
    /// Ink-black, high contrast.
    Sumi,
    /// Cherry blossom.
    Sakura,
    /// Wisteria lavender.
    Fuji,
    /// Sea teal.
    Umi,
    /// Amber and honey.
    Kohaku,
    /// Deep night, near-black in dark mode.
    Yoru,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    Compact,
    Comfortable,
    Spacious,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiStyle {
    /// Rounded, floating toolbar.
    Soft,
    /// Flatter, square-ish controls.
    Crisp,
    /// Fully rounded, pill-shaped controls.
    Round,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    pub theme: Theme,
    pub palette: Palette,
    pub accent: String,
    pub style: UiStyle,
    pub density: Density,
    pub animations: bool,
    /// Windows 11 Mica backdrop behind the browser chrome.
    pub translucency: bool,
    pub show_bookmarks_bar: bool,
    pub show_home_button: bool,
    pub zoom_percent: u32,
    /// Zoom chosen per site (host → percent); sites at the default zoom are absent.
    pub site_zoom: std::collections::BTreeMap<String, u32>,
    /// Sites the engine darkens in the dark theme, as hosts without "www.".
    pub dark_sites: Vec<String>,
    /// Page context menus drawn by Mizu (off: the engine's own menu).
    pub mizu_page_menu: bool,
    /// "top" (tab strip) or "side" (vertical tabs in a sidebar).
    pub tab_layout: String,
    /// Vertical tabs sidebar shows icons only.
    pub sidebar_collapsed: bool,
    /// Vertical tabs sidebar width in CSS pixels (resizable by dragging its edge).
    pub sidebar_width: u32,
    /// New tab page background: "wave" (default), a built-in gradient, "none", or "image" (a
    /// picture kept in the new tab page's own local storage).
    pub newtab_background: String,
    /// Tint the window frame with the accent colour.
    pub accent_tint: bool,
    /// Interface font: "" (Mizu standard), "system" (the Windows UI font) or a family name.
    pub ui_font: String,
    /// Toolbar buttons that can be hidden.
    pub toolbar_star: bool,
    pub toolbar_shield: bool,
    pub toolbar_media: bool,
    /// Downloads button: "auto" (once something was downloaded) or "always".
    pub toolbar_downloads: String,
    pub newtab_clock: bool,
    pub newtab_shield_stats: bool,
    pub newtab_shortcuts: bool,
    /// Widgets: what is playing, recently closed tabs, a notepad.
    pub newtab_now_playing: bool,
    pub newtab_recent: bool,
    pub newtab_notes: bool,
    /// Shortcut tiles: "small", "medium" or "large".
    pub newtab_tile_size: String,
    /// Name used in the greeting ("Good evening, Sen").
    pub newtab_name: String,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            palette: Palette::Mizu,
            accent: "#2f7de1".into(),
            style: UiStyle::Soft,
            density: Density::Comfortable,
            animations: true,
            translucency: true,
            show_bookmarks_bar: true,
            show_home_button: false,
            zoom_percent: 100,
            site_zoom: std::collections::BTreeMap::new(),
            dark_sites: Vec::new(),
            mizu_page_menu: true,
            tab_layout: "top".into(),
            sidebar_collapsed: false,
            sidebar_width: 252,
            newtab_background: "wave".into(),
            accent_tint: false,
            ui_font: String::new(),
            toolbar_star: true,
            toolbar_shield: true,
            toolbar_media: true,
            toolbar_downloads: "auto".into(),
            newtab_clock: true,
            newtab_shield_stats: true,
            newtab_shortcuts: true,
            newtab_now_playing: true,
            newtab_recent: false,
            newtab_notes: false,
            newtab_tile_size: "medium".into(),
            newtab_name: String::new(),
        }
    }
}

// ───────────────────────────── Search ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchSettings {
    /// Id of the active engine (built-in or custom).
    pub engine: String,
    pub custom_engines: Vec<SearchEngine>,
    /// Suggest matching history and bookmarks while typing (local only, nothing is sent).
    pub local_suggestions: bool,
    /// Ask the search engine for query suggestions while typing (never in private windows).
    pub remote_suggestions: bool,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            engine: "duckduckgo".into(),
            custom_engines: Vec::new(),
            local_suggestions: true,
            remote_suggestions: true,
        }
    }
}

impl SearchSettings {
    pub fn all_engines(&self) -> Vec<SearchEngine> {
        let mut all = builtin_search_engines();
        all.extend(self.custom_engines.iter().cloned());
        all
    }

    pub fn find_engine(&self, id: &str) -> Option<SearchEngine> {
        self.all_engines().into_iter().find(|e| e.id == id)
    }

    pub fn active_engine(&self) -> SearchEngine {
        self.find_engine(&self.engine)
            .unwrap_or_else(|| builtin_search_engines().remove(0))
    }
}

// ───────────────────────────── Privacy ─────────────────────────────

/// Maps 1:1 to the engine's built-in tracking prevention levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackingPrevention {
    Off,
    Basic,
    Balanced,
    Strict,
}

/// A content-blocking filter list in uBlock Origin / Adblock Plus syntax.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterListSubscription {
    pub id: String,
    pub name: String,
    /// HTTPS URL the list is downloaded from. Empty for the bundled list.
    #[serde(default)]
    pub url: String,
    pub enabled: bool,
    /// Shipped with Mizu (cannot be removed, only disabled).
    #[serde(default)]
    pub builtin: bool,
}

pub const BUNDLED_LIST_ID: &str = "mizu-shield";

pub fn builtin_filter_lists() -> Vec<FilterListSubscription> {
    let remote = |id: &str, name: &str, url: &str, enabled: bool| FilterListSubscription {
        id: id.into(),
        name: name.into(),
        url: url.into(),
        enabled,
        builtin: true,
    };
    vec![
        FilterListSubscription {
            id: BUNDLED_LIST_ID.into(),
            name: "Mizu Shield – essential trackers".into(),
            url: String::new(),
            enabled: true,
            builtin: true,
        },
        remote("ublock-filters", "uBlock filters", "https://ublockorigin.github.io/uAssets/filters/filters.min.txt", true),
        remote("ublock-privacy", "uBlock filters – Privacy", "https://ublockorigin.github.io/uAssets/filters/privacy.min.txt", true),
        remote("ublock-unbreak", "uBlock filters – Unbreak", "https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt", true),
        remote("ublock-badware", "uBlock filters – Badware risks", "https://ublockorigin.github.io/uAssets/filters/badware.min.txt", true),
        remote("easylist", "EasyList", "https://easylist.to/easylist/easylist.txt", true),
        remote("easyprivacy", "EasyPrivacy", "https://easylist.to/easylist/easyprivacy.txt", true),
        remote("peter-lowe", "Peter Lowe's Ad and tracking server list", "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=0&mimetype=plaintext", true),
        remote("ublock-annoyances", "uBlock filters – Annoyances", "https://ublockorigin.github.io/uAssets/filters/annoyances-others.txt", false),
        remote("easylist-cookie", "EasyList Cookie (consent banners)", "https://secure.fanboy.co.nz/fanboy-cookiemonster.txt", false),
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacySettings {
    pub tracking_prevention: TrackingPrevention,
    /// Refuse cookies set or read by sites embedded in another site (ad and tracker
    /// iframes). Engine-level, so it needs a restart.
    pub block_third_party_cookies: bool,
    /// Network + cosmetic blocking with the filter lists below.
    pub content_blocking: bool,
    pub filter_lists: Vec<FilterListSubscription>,
    /// User-written rules in uBlock syntax.
    pub custom_rules: String,
    /// Sites where content blocking is disabled (hostnames).
    pub allowlist: Vec<String>,
    /// Delete cookies and site data of sites not visited for this many days (0 = never).
    pub cookie_cleanup_days: u32,
    /// Sites never cleaned up ("keep me signed in"), as hosts without "www.".
    pub keep_signed_in: Vec<String>,
    /// Sites allowed to open an application without asking: (origin, scheme), e.g.
    /// ("https://store.steampowered.com", "steam").
    pub external_apps: Vec<ExternalAppRule>,
    /// Send the Global Privacy Control signal (`Sec-GPC: 1`).
    pub global_privacy_control: bool,
    /// Open links without tracking parameters (`utm_source`, `gclid` …).
    pub strip_tracking: bool,
    /// Try `https://` before loading an `http://` page.
    pub https_first: bool,
    /// Sites the user chose to open over HTTP (HTTPS-First leaves them alone).
    pub http_allowed: Vec<String>,
    /// Fingerprinting defence: "standard", "strict" or "off".
    pub fingerprinting: String,
    /// Sites where fingerprinting defence is off.
    pub fingerprint_exceptions: Vec<String>,
    /// Let the engine offer to save passwords. Off by default: Mizu Passwords does this.
    pub engine_password_saving: bool,
    pub engine_autofill: bool,
    /// Mizu Passwords: offer to save logins and fill them from the address bar.
    pub password_manager: bool,
    pub clear_on_exit: ClearOnExit,
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self {
            tracking_prevention: TrackingPrevention::Balanced,
            block_third_party_cookies: true,
            content_blocking: true,
            filter_lists: builtin_filter_lists(),
            custom_rules: String::new(),
            allowlist: Vec::new(),
            external_apps: Vec::new(),
            cookie_cleanup_days: 0,
            keep_signed_in: Vec::new(),
            global_privacy_control: true,
            strip_tracking: true,
            https_first: true,
            http_allowed: Vec::new(),
            fingerprinting: "standard".into(),
            fingerprint_exceptions: Vec::new(),
            engine_password_saving: false,
            engine_autofill: false,
            password_manager: true,
            clear_on_exit: ClearOnExit::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ClearOnExit {
    pub history: bool,
    pub cookies: bool,
    pub cache: bool,
    pub site_storage: bool,
    pub downloads: bool,
}

// ───────────────────────────── Security ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecuritySettings {
    /// Microsoft Defender SmartScreen phishing/malware checks performed by the engine.
    /// Note: URLs are checked against a Microsoft service.
    pub smartscreen: bool,
    /// Block pop-ups that were not triggered by a user gesture.
    pub block_unrequested_popups: bool,
}

impl Default for SecuritySettings {
    fn default() -> Self {
        Self {
            smartscreen: true,
            block_unrequested_popups: true,
        }
    }
}

// ───────────────────────────── Downloads ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadSettings {
    /// Empty means the system Downloads folder.
    pub directory: String,
    pub ask_where_to_save: bool,
    pub open_panel_on_start: bool,
    /// PDFs, pictures, video, music and text open in a Mizu tab; other files in their app.
    pub open_in_mizu: bool,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self { directory: String::new(), ask_where_to_save: false, open_panel_on_start: false, open_in_mizu: true }
    }
}

// ───────────────────────────── Tabs ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewTabPosition {
    AfterCurrent,
    End,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabSettings {
    pub new_tab_position: NewTabPosition,
    /// Suspend background tabs after a period of inactivity (frees CPU and memory).
    pub sleeping_tabs: bool,
    pub sleep_after_minutes: u32,
    pub switch_to_new_tabs_from_links: bool,
    /// Tree tabs: in the sidebar, tabs opened from a page sit under it.
    pub tree_tabs: bool,
}

impl Default for TabSettings {
    fn default() -> Self {
        Self {
            new_tab_position: NewTabPosition::AfterCurrent,
            sleeping_tabs: true,
            sleep_after_minutes: 30,
            switch_to_new_tabs_from_links: false,
            tree_tabs: true,
        }
    }
}

// ───────────────────────────── Performance ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceSettings {
    /// Ask the engine to keep memory low for tabs that are not visible.
    pub efficiency_mode: bool,
    /// Requires restart.
    pub hardware_acceleration: bool,
    /// While you type an address, connect to the likely site ahead of time.
    pub preconnect: bool,
    /// After start, load pinned tabs one by one in the background.
    pub load_pinned_tabs: bool,
}

impl Default for PerformanceSettings {
    fn default() -> Self {
        Self {
            efficiency_mode: true,
            hardware_acceleration: true,
            preconnect: true,
            load_pinned_tabs: true,
        }
    }
}

// ───────────────────────────── Media ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoplayPolicy {
    /// Engine default: muted autoplay allowed, audible autoplay after interaction.
    Default,
    /// No media plays before the user interacts with the page.
    RequireInteraction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaSettings {
    /// Requires restart.
    pub autoplay: AutoplayPolicy,
    /// Show a picture-in-picture button on videos (Alt+Shift+P always works).
    pub pip_button: bool,
    /// Where the button sits on the video: "top-right" or "top-left".
    pub pip_position: String,
    /// Icon-only button.
    pub pip_compact: bool,
    /// Previous/next video and 10-second skip buttons in the picture-in-picture window.
    pub pip_controls: bool,
    /// Media hub: the toolbar's music button and panel, the media keys and the new tab card.
    pub media_hub: bool,
    /// When a tab starts playing, pause the others.
    pub pause_others: bool,
    /// Volume chosen per site in the media panel, in percent (origins at 100% are absent).
    pub site_volumes: std::collections::BTreeMap<String, u32>,
    /// "Open in media player" for videos and media links: "" picks the first player found,
    /// "off" hides it, or a player id ("vlc", "mpv", "potplayer", "mpc-hc", "mpc-be").
    pub player: String,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            autoplay: AutoplayPolicy::Default,
            pip_button: true,
            pip_position: "top-right".into(),
            pip_compact: false,
            pip_controls: true,
            media_hub: true,
            pause_others: false,
            site_volumes: std::collections::BTreeMap::new(),
            player: String::new(),
        }
    }
}

// ───────────────────────────── Advanced ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedSettings {
    pub developer_tools: bool,
    /// Load unpacked extensions from the profile (e.g. uBlock Origin Lite). Requires restart.
    pub extensions: bool,
    /// Check installed userscripts for new versions once a day.
    pub userscript_auto_update: bool,
}

impl Default for AdvancedSettings {
    fn default() -> Self {
        Self {
            developer_tools: true,
            extensions: true,
            userscript_auto_update: true,
        }
    }
}

/// Experimental features (Settings → Experimental).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LabsSettings {
    /// The engine darkens light websites. Requires restart.
    pub force_dark_pages: bool,
    /// Thin scrollbars that widen on hover, like Windows 11. Requires restart.
    pub overlay_scrollbars: bool,
    /// Large downloads in several parallel connections. Requires restart.
    pub parallel_downloads: bool,
    /// Double-clicking a tab closes it.
    pub double_click_closes_tab: bool,
    /// The mouse wheel over the tab strip switches tabs.
    pub wheel_switches_tabs: bool,
    /// Pictures and video a little darker while the theme is dark.
    pub dim_pictures: bool,
    /// Websites are asked for less animation. Requires restart.
    pub less_motion: bool,
    /// Selecting, copying and right-clicking work where a site switches them off.
    pub unlock_copy: bool,
    /// YouTube without Shorts.
    pub hide_shorts: bool,
}

/// A site that may open links of one scheme in its application without asking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalAppRule {
    pub origin: String,
    pub scheme: String,
}
