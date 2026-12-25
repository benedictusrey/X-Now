// Copyright (c) 2026 Benedictus Reynaldo Hartanto (@benedictusrey). All rights reserved.
// X-Now — High-performance desktop client for X (https://github.com/benedictusrey/X-Now)
// Licensed under the MIT License.

#[cfg(windows)]
mod audio;
mod downloader;
mod settings;
mod tray;
#[cfg(windows)]
mod webview_sleep;

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Condvar, Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};

use tauri::{
    webview::{NewWindowResponse, PageLoadEvent},
    window::Color,
    AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder,
};
use tauri_plugin_shell::ShellExt;

use downloader::{is_safe_http_url, is_x_media_url};

const X_WINDOW_LABEL: &str = "x";
const DOWNLOADER_WINDOW_LABEL: &str = "downloader";
const DEFAULT_WINDOW_WIDTH: f64 = 1300.0;
const DEFAULT_WINDOW_HEIGHT: f64 = 850.0;
const MIN_WINDOW_WIDTH: f64 = 900.0;
const MIN_WINDOW_HEIGHT: f64 = 600.0;
const DOWNLOADER_WINDOW_WIDTH: f64 = 1040.0;
const DOWNLOADER_WINDOW_HEIGHT: f64 = 760.0;
const DOWNLOADER_MIN_WIDTH: f64 = 680.0;
const DOWNLOADER_MIN_HEIGHT: f64 = 560.0;
/// Show the window by now even if X has not answered (slow or no network).
const REVEAL_FALLBACK: std::time::Duration = std::time::Duration::from_secs(3);
/// A page that has not drawn X-Now's window buttons by now gets the system frame.
const FRAME_FALLBACK: std::time::Duration = std::time::Duration::from_secs(6);

/// Page scripts, injected in this order: media tools and overlays first, then
/// the rail controls and the Settings panel that build on them. The brand icon
/// placeholder becomes a data URI, so the page needs no asset protocol.
fn helper_script() -> String {
    let brand = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        include_bytes!("../../icons/128x128.png"),
    );
    concat!(
        include_str!("../../frontend/x-frame.js"),
        include_str!("../../frontend/x-tools.js"),
        include_str!("../../frontend/x-rail.js"),
        include_str!("../../frontend/x-settings.js"),
    )
    .replace(
        "__XNOW_BRAND_ICON__",
        &format!("data:image/png;base64,{brand}"),
    )
    .replace("__XNOW_VERSION__", env!("CARGO_PKG_VERSION"))
}

/// WebView2 browser arguments for the X window. The wry defaults
/// (--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection) are kept
/// and joined with the two rendering fixes below — overriding the args
/// REPLACES the defaults, so the defaults must be spelled out here.
///
/// 1. CalculateNativeWinOcclusion is DISABLED because Chromium's native-window
///    occlusion tracker on Windows misclassifies this window during heavy GPU
///    churn — exactly what X's feed does when video posts start/stop around
///    static text/image posts — and then treats the window as "occluded": the
///    compositor throttles/skips frame production and the restored window
///    paints as a bleached surface until another resize forces a repaint.
///
/// 2. --disable-direct-composition-video-overlays (the switch) because
///    Chromium's DirectComposition video OVERLAY planes detach/re-attach on
///    every window geometry change; during a restore/resize the overlay and
///    the compositor surface resize out of sync, leaving a one-frame BLACK
///    BAND at the window edge (the dark default background showing where the
///    overlay had been — the "shadowing" glitch reports). With overlays off,
///    video is composited into the normal surface and follows every geometry
///    change atomically. Each fix is independently toggleable for bisecting:
///    --no-occlusion-fix / --no-gpu-video-overlays-fix.
/// --autoplay-policy lets "Unmute videos when X-Now is active" play with sound right
/// after launch. The page still decides the mute state; this only lifts the autoplay block.
const DEFAULT_WEBVIEW_BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion --disable-direct-composition-video-overlays --autoplay-policy=no-user-gesture-required";

/// Guards the playback watchdog so it is spawned at most once per live window,
/// and reset cleanly if the window closes.
static WATCHDOG_STARTED: AtomicBool = AtomicBool::new(false);
static PAUSE_RECHECK_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// The main window has finished loading a page at least once.
static PAGE_LOADED: AtomicBool = AtomicBool::new(false);
/// The current page has drawn X-Now's window buttons (its first `window_control` call).
static FRAME_READY: AtomicBool = AtomicBool::new(false);
/// Counts page loads, so an older load's fallback timer does nothing.
static PAGE_LOADS: AtomicU32 = AtomicU32::new(0);

struct WatchdogGuard;
impl Drop for WatchdogGuard {
    fn drop(&mut self) {
        WATCHDOG_STARTED.store(false, Ordering::Release);
    }
}

/// Inner size in logical pixels, outer position in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
struct WorkAreaFrame {
    width: f64,
    height: f64,
    x: i32,
    y: i32,
}

/// The preferred size, shrunk to what the work area can hold, centred in it.
/// `overhead` is the system frame around the content, in physical pixels.
fn compute_centered_work_area_frame(
    (work_x, work_y): (i32, i32),
    (work_width, work_height): (u32, u32),
    overhead: (u32, u32),
    scale: f64,
    preferred: (f64, f64),
) -> WorkAreaFrame {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let fit = |work: u32, overhead: u32, wanted: f64| {
        let room = (work as f64 - overhead as f64).max(0.0);
        let inner = (wanted * scale).min(room);
        (inner / scale, ((room - inner) / 2.0).floor() as i32)
    };
    let (width, dx) = fit(work_width, overhead.0, preferred.0);
    let (height, dy) = fit(work_height, overhead.1, preferred.1);
    WorkAreaFrame {
        width,
        height,
        x: work_x + dx,
        y: work_y + dy,
    }
}

fn is_window_hidden_state(minimized: Option<bool>, visible: Option<bool>) -> bool {
    // On Wayland, is_minimized() is unsupported (None); treat that as not minimized
    // and rely on visibility so playback isn't permanently paused.
    minimized.unwrap_or(false) || !visible.unwrap_or(false)
}

fn is_wayland_session() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

/// Sizes and centres a new window on `anchor_monitor`. The minimum size is
/// lowered on small or highly scaled screens, so the window always fits.
fn fit_window_to_work_area_on_monitor(
    window: &tauri::WebviewWindow,
    anchor_monitor: Option<tauri::Monitor>,
    preferred: (f64, f64),
    minimum: (f64, f64),
) {
    let Ok(inner) = window.inner_size() else {
        return;
    };
    let Ok(outer) = window.outer_size() else {
        return;
    };
    let Some(monitor) = anchor_monitor
        .or_else(|| window.current_monitor().ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten())
    else {
        return;
    };
    let scale = monitor.scale_factor();
    let work = monitor.work_area();
    let frame = compute_centered_work_area_frame(
        (work.position.x, work.position.y),
        (work.size.width, work.size.height),
        (
            outer.width.saturating_sub(inner.width),
            outer.height.saturating_sub(inner.height),
        ),
        scale,
        preferred,
    );
    let _ = window.set_min_size(Some(tauri::LogicalSize::new(
        minimum.0.min(frame.width),
        minimum.1.min(frame.height),
    )));
    // Move first: a monitor with another scale rescales the window on arrival.
    if !is_wayland_session() {
        let _ = window.set_position(tauri::PhysicalPosition::new(frame.x, frame.y));
    }
    let _ = window.set_size(tauri::LogicalSize::new(frame.width, frame.height));
}

/// Webview diagnostics mode (`--webview-diagnostics`): set once at launch,
/// read by the watchdog and the window-event paths to gate the detailed
/// per-transition logging (GPU, webview, audio state).
static WEBVIEW_DIAGNOSTICS: AtomicBool = AtomicBool::new(false);

/// Wake signal for the playback watchdog: window events (restore, focus,
/// resize, close, tray show/hide) interrupt the watchdog's wait so a
/// hidden↔visible transition is applied IMMEDIATELY instead of at the next
/// poll tick. This is what lets the watchdog fall back to a 5 s cadence while
/// the window stays hidden (idle-aware battery/CPU savings) without delaying
/// the pause/resume reaction.
static WATCHDOG_WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// Safety-net cadence while the window stays hidden. The normal reaction is
/// event-driven (instant); this only bounds the delay for transitions no event
/// reaches (some driver/desktop edge paths bypass both Win32 messages and the
/// tao event loop).
const HIDDEN_POLL: std::time::Duration = std::time::Duration::from_secs(5);

/// wry's built-in WebView2 browser arguments (see wry 0.55's
/// `create_environment`): overriding `additional_browser_args` REPLACES them,
/// so they must always be re-stated in every composed argument string.
const WRY_DEFAULT_BROWSER_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

/// Chromium feature flag composing the occlusion workaround and its toggle
/// switches (see compose_webview_browser_args). GPU-compositor experiments go
/// through --webview-args (e.g. "--disable-gpu-compositing") rather than a
/// dedicated flag — the shipped GPU-side mitigation IS the occlusion fix.
const GPU_OCCLUSION_FIX_FEATURE: &str = "CalculateNativeWinOcclusion";

/// Chromium switch for the video-overlay workaround (see
/// DEFAULT_WEBVIEW_BROWSER_ARGS). A bare switch (not a feature), so it is
/// removed by exact token match, not from the --disable-features list.
const GPU_VIDEO_OVERLAY_SWITCH: &str = "--disable-direct-composition-video-overlays";

/// Per-launch configuration for the WebView2 GPU/occlusion workarounds and
/// the diagnostics mode.
///
/// CLI flags (checked in order, first match wins per group):
/// - `--webview-default` — restore the plain wry defaults AND the stock white
///   window background (drops both rendering workarounds; escape hatch if
///   either ever misbehaves).
/// - `--no-occlusion-fix` — drop only the occlusion-tracker fix, keep the
///   dark background and the video-overlay fix (bisecting).
/// - `--no-gpu-video-overlays-fix` — drop only the video-overlay fix, keep
///   the occlusion fix and the dark background (bisecting the black-band
///   workaround itself).
/// - `--webview-args "..."` — FULL override for support sessions (e.g.
///   `--webview-args "--disable-gpu-compositing"` to test the GPU compositor).
/// - `--webview-diagnostics` — log the webview's real GPU/runtime state.
///
/// `XNOW_WEBVIEW_ARGS` (environment) behaves like `--webview-args` for
/// installed copies where editing the shortcut is impractical.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LaunchConfig {
    /// Final WebView2 browser arguments passed to wry.
    webview_args: String,
    /// Pin the window background to X's dark surface (the white-flash fix).
    /// `--webview-default` restores the stock white background. The runtime
    /// then RE-SYNCS this color to the page's real theme background (see
    /// detect_page_theme_color) so unpainted compositor gaps never contrast
    /// with the rendered content while scrolling.
    dark_background: bool,
    /// Log the webview GPU/runtime state at startup and on hidden/visible
    /// transitions (diagnostics mode).
    webview_diagnostics: bool,
}

impl LaunchConfig {
    /// Stock launch: wry defaults + the occlusion fix + the dark background
    /// (the shipped behavior).
    fn stock() -> Self {
        LaunchConfig {
            webview_args: DEFAULT_WEBVIEW_BROWSER_ARGS.to_string(),
            dark_background: true,
            webview_diagnostics: false,
        }
    }
}

/// Pure helper: compose the final browser-args string from the stock one and
/// an optional override.
///
/// - `Some(args)` wins wholesale — the caller's string is used verbatim (with
///   the wry defaults re-injected when absent, so a user override never
///   accidentally re-enables the msWebOOUI mini-menu or SmartScreen). An empty
///   string is treated as "not provided".
/// - `None` keeps the stock args.
fn compose_webview_browser_args(stock: &str, override_args: Option<&str>) -> String {
    let Some(args) = override_args.map(str::trim).filter(|args| !args.is_empty()) else {
        return stock.to_string();
    };
    // Re-inject the wry defaults unless the override already carries them:
    // they exist to suppress UI papercuts, not rendering behavior, and must
    // survive user experiments.
    if args.contains("msWebOOUI") {
        args.to_string()
    } else {
        format!("{WRY_DEFAULT_BROWSER_ARGS} {args}")
    }
}

/// Pure helper: drop one Chromium feature from a `--disable-features=` list
/// (used by the `--no-occlusion-fix` / `--no-gpu-fix` bisect switches).
fn remove_disabled_feature(args: &str, feature: &str) -> String {
    let mut result = String::with_capacity(args.len());
    for token in args.split_whitespace() {
        if let Some(list) = token.strip_prefix("--disable-features=") {
            let kept: Vec<&str> = list
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty() && *item != feature)
                .collect();
            if !kept.is_empty() {
                result.push_str("--disable-features=");
                result.push_str(&kept.join(","));
                result.push(' ');
            }
        } else {
            result.push_str(token);
            result.push(' ');
        }
    }
    result.trim_end().to_string()
}

/// Pure helper: drop one whole Chromium switch (e.g.
/// `--disable-direct-composition-video-overlays`) from a whitespace-separated
/// browser-args string (the overlay fix is a bare switch, not a
/// --disable-features list entry).
fn remove_browser_switch(args: &str, switch: &str) -> String {
    args.split_whitespace()
        .filter(|token| *token != switch)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Resolve the per-launch configuration from the process arguments and the
/// `XNOW_WEBVIEW_ARGS` environment override.
fn resolve_launch_config<I, S>(args: I) -> LaunchConfig
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut config = LaunchConfig::stock();
    let mut iter = args.into_iter().peekable();
    let mut explicit_override: Option<String> = None;

    while let Some(arg) = iter.next() {
        let arg = arg.as_ref();
        match arg {
            "--webview-default" => {
                // Plain wry behavior: the stock args minus BOTH rendering
                // workarounds, and the stock (white) window background back.
                // Orthogonal to --webview-diagnostics (flags stay
                // order-independent).
                config.webview_args =
                    remove_disabled_feature(&config.webview_args, GPU_OCCLUSION_FIX_FEATURE);
                config.webview_args =
                    remove_browser_switch(&config.webview_args, GPU_VIDEO_OVERLAY_SWITCH);
                config.dark_background = false;
            }
            "--no-occlusion-fix" => {
                config.webview_args =
                    remove_disabled_feature(&config.webview_args, GPU_OCCLUSION_FIX_FEATURE);
            }
            "--no-gpu-video-overlays-fix" => {
                config.webview_args =
                    remove_browser_switch(&config.webview_args, GPU_VIDEO_OVERLAY_SWITCH);
            }
            "--webview-args" => {
                explicit_override = iter.next().map(|value| value.as_ref().to_string());
            }
            other if other.starts_with("--webview-args=") => {
                explicit_override = Some(other["--webview-args=".len()..].to_string());
            }
            "--webview-diagnostics" => {
                config.webview_diagnostics = true;
            }
            _ => {}
        }
    }

    let flag_override = explicit_override.as_deref();
    if let Some(value) = flag_override {
        config.webview_args = compose_webview_browser_args(&config.webview_args, Some(value));
    }
    // Environment override (same semantics as --webview-args) for installed
    // copies. Its only precedence over the flag is that it also works when
    // the flag cannot be added (fixed shortcuts); when both are present the
    // flag wins as the more explicit signal.
    if explicit_override.is_none() {
        if let Ok(value) = std::env::var("XNOW_WEBVIEW_ARGS") {
            config.webview_args = compose_webview_browser_args(&config.webview_args, Some(&value));
        }
    }

    config
}

/// Interrupt the watchdog's wait so it re-evaluates the window state now.
fn wake_watchdog() {
    let mut pending = WATCHDOG_WAKE
        .0
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    *pending = true;
    WATCHDOG_WAKE.1.notify_all();
}

/// Parse a CSS color string (`rgb(255, 255, 255)`, `#0f1419`, `transparent`)
/// into a native window color. Returns None when there is no opaque RGB
/// triple to pin (the caller keeps the current background).
fn parse_css_color_to_native(value: &str) -> Option<Color> {
    let v = value.trim().to_lowercase();
    if v.is_empty() || v == "transparent" {
        return None;
    }
    if let Some(hex) = v.strip_prefix('#') {
        // Slicing below counts bytes; a non-ASCII value would panic, and panic=abort kills the app.
        if !hex.is_ascii() {
            return None;
        }
        return match hex.len() {
            3 => Some(Color(
                u8::from_str_radix(&hex[0..1].repeat(2), 16).ok()?,
                u8::from_str_radix(&hex[1..2].repeat(2), 16).ok()?,
                u8::from_str_radix(&hex[2..3].repeat(2), 16).ok()?,
                255,
            )),
            6 => Some(Color(
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
                255,
            )),
            _ => None,
        };
    }
    if v.starts_with("rgb") {
        let nums: Vec<u8> = v
            .split(|c: char| !c.is_ascii_digit())
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<u8>().ok())
            .collect();
        if nums.len() >= 3 {
            return Some(Color(nums[0], nums[1], nums[2], 255));
        }
    }
    // Bare "r,g,b" component list (the XNOWBG: title-ping payload).
    if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == ',') {
        let parts: Vec<u8> = v.split(',').filter_map(|s| s.parse::<u8>().ok()).collect();
        if parts.len() == 3 {
            return Some(Color(parts[0], parts[1], parts[2], 255));
        }
    }
    None
}

/// The page tools ping the native side with the theme's background via a
/// `XNOWBG:r,g,b` document title. This applies it to the webview so the
/// unpainted-surface color matches the rendered theme exactly (a compositor
/// raster gap while scrolling then fills with the SAME color as the content
/// around it — invisible — instead of flashing dark-on-light or vice versa).
/// The colour is saved too, so the next launch starts on it.
fn apply_page_theme_background(window: &tauri::WebviewWindow, css_rgb: &str) {
    if let Some(color) = parse_css_color_to_native(css_rgb) {
        let _ = window.set_background_color(Some(color));
        let rgb = Some([color.0, color.1, color.2]);
        if settings::read(|s| s.page_background) != rgb {
            settings::mutate(|s| s.page_background = rgb);
        }
    }
}

/// The window colour before X has painted anything: X's colour from the last
/// run, or the system's light or dark on the very first launch.
fn launch_background(saved: Option<[u8; 3]>, os_dark: bool) -> Color {
    let [r, g, b] = saved.unwrap_or(if os_dark { [0; 3] } else { [255; 3] });
    Color(r, g, b, 255)
}

/// X's three palettes, told apart by their page colour.
fn theme_name([r, g, b]: [u8; 3]) -> &'static str {
    match u32::from(r) + u32::from(g) + u32::from(b) {
        0..=40 => "black",
        41..=380 => "dim",
        _ => "light",
    }
}

fn os_is_dark(window: &tauri::WebviewWindow) -> bool {
    matches!(window.theme(), Ok(tauri::Theme::Dark))
}

/// Labels for OAuth popup windows created by the login flow (X's Google/Apple
/// sign-in opens `target=_blank` popups that relay the token back via
/// `postMessage` — they must open INSIDE the app, not in an external browser).
#[cfg(windows)]
static POPUP_COUNTER: AtomicU32 = AtomicU32::new(0);

/// What X-Now does when a page asks to open a new window.
#[derive(Debug, PartialEq, Eq)]
enum NewWindow {
    /// Google, Apple or Microsoft sign-in: a managed popup that shares X's
    /// profile, so the token relay back to the opener still works.
    SignIn,
    /// X's own login or sign-up pages load in the main window. As a popup they
    /// closed themselves on the x.com hop and the main window never reloaded.
    MainWindow,
    /// Any other site: the OS default browser.
    External,
    /// Plain X pages: WebView2 opens them as usual.
    Allow,
}

/// Sign-in provider hosts, matched on whole host names only.
const SIGN_IN_HOSTS: [&str; 5] = [
    "accounts.google.com",
    "appleid.apple.com",
    "idmsa.apple.com",
    "login.microsoftonline.com",
    "login.live.com",
];

fn is_x_host(host: &str) -> bool {
    host == "x.com"
        || host.ends_with(".x.com")
        || host == "twitter.com"
        || host.ends_with(".twitter.com")
}

/// Hosts/schemes permitted in same-window navigation or embedded subframes
/// (`about:blank` bootstrap frames, Google Sign-In button iframes, Apple/captcha
/// challenges). WebKitGTK invokes `on_navigation` for subframes too.
fn is_allowed_in_page_navigation(url: &Url) -> bool {
    if matches!(url.scheme(), "about" | "blob" | "data") {
        return true;
    }
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    if is_x_host(&host) {
        return true;
    }
    if host == "accounts.google.com" && url.path().starts_with("/gsi/") {
        return true;
    }
    matches!(
        host.as_str(),
        "appleid.apple.com"
            | "appleid.cdn-apple.com"
            | "recaptcha.net"
            | "www.recaptcha.net"
            | "challenges.cloudflare.com"
    ) || host.ends_with(".recaptcha.net")
        || host.ends_with(".arkoselabs.com")
        || host.ends_with(".funcaptcha.com")
}

/// Pages where the user signs in, signs up or adds an account.
fn is_auth_page(url: &Url) -> bool {
    is_x_host(url.host_str().unwrap_or(""))
        && (matches!(url.path(), "/" | "/login" | "/logout" | "/signup")
            || ["/login/", "/i/flow/", "/i/jf/", "/i/oauth", "/account/"]
                .iter()
                .any(|start| url.path().starts_with(start)))
}

fn on_auth_page(app: &AppHandle) -> bool {
    app.get_webview_window(X_WINDOW_LABEL)
        .and_then(|window| window.url().ok())
        .is_some_and(|url| is_auth_page(&url))
}

/// X's session cookie. Reads through the webview, so never call it on the UI thread.
#[cfg(windows)]
fn has_session_cookie(window: &tauri::WebviewWindow) -> bool {
    window
        .cookies_for_url("https://x.com/".parse().unwrap())
        .is_ok_and(|cookies| cookies.iter().any(|cookie| cookie.name() == "auth_token"))
}

/// A sign-in popup has reached X, so its job is done: close it and bring the
/// main window forward. The main window reloads only when the popup signed the
/// user in and the page did not notice; a sign-in still in progress there (a
/// code to type, for example) is left alone.
#[cfg(windows)]
fn finish_sign_in_popup(popup: tauri::WebviewWindow) {
    std::thread::spawn(move || {
        // Time for the popup's own script to hand the result to X.
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let app = popup.app_handle().clone();
        let _ = popup.close();
        let Some(main) = app.get_webview_window(X_WINDOW_LABEL) else {
            return;
        };
        let _ = main.set_focus();
        std::thread::sleep(std::time::Duration::from_secs(2));
        if on_auth_page(&app) && has_session_cookie(&main) {
            let _ = main.eval("window.location.replace('https://x.com/home');");
        }
    });
}

fn classify_new_window(url: &Url) -> NewWindow {
    // window.open() with no address starts on about:blank; sign-in SDKs
    // navigate that window to the provider afterwards.
    if url.as_str() == "about:blank" {
        return NewWindow::SignIn;
    }
    let host = url.host_str().unwrap_or("");
    if is_x_host(host) {
        let path = url.path();
        let is_flow = path.starts_with("/i/flow/")
            || path == "/login"
            || path.starts_with("/login/")
            || path.starts_with("/i/oauth");
        return if is_flow {
            NewWindow::MainWindow
        } else {
            NewWindow::Allow
        };
    }
    let is_provider = SIGN_IN_HOSTS
        .iter()
        .any(|known| host == *known || host.ends_with(&format!(".{known}")));
    if url.scheme() == "https" && is_provider {
        NewWindow::SignIn
    } else {
        NewWindow::External
    }
}

/// Sign-in state as the page reports it. `Unknown` until the first report, so
/// a popup opened while the page is still loading is never taken for a sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Session {
    Unknown,
    Out,
    In,
}

static SESSION: Mutex<Session> = Mutex::new(Session::Unknown);

/// Next state for a page report, and whether it completes a sign-in (Out -> In).
/// Only that completion closes the sign-in popups: a reload or a popup opened
/// while already signed in must leave them alone.
fn on_session_report(prev: Session, signed_in: bool) -> (Session, bool) {
    let next = if signed_in { Session::In } else { Session::Out };
    (next, prev == Session::Out && next == Session::In)
}

/// Records a page report in `SESSION`; true when it completes a sign-in.
fn report_session(signed_in: bool) -> bool {
    let mut session = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let (next, completed) = on_session_report(*session, signed_in);
    *session = next;
    completed
}

fn is_signed_in() -> bool {
    *SESSION.lock().unwrap_or_else(|e| e.into_inner()) == Session::In
}

pub(crate) fn x_data_directory(app: &AppHandle) -> Result<PathBuf, String> {
    // Keep the existing Personal WebView2 data directory so removing the
    // profile manager does not sign the current X session out.
    app.path()
        .app_data_dir()
        .map(|path| path.join("profiles").join("profile-personal"))
        .map_err(|error| error.to_string())
}

/// JS that pauses everything via the page helpers and returns a diagnostics report.
const PAUSE_JS: &str = r#"(function(){
    if (window.__onWindowHidden) window.__onWindowHidden();
    return window.__xnowPauseReport ? window.__xnowPauseReport() : 'no-report';
})()"#;

/// Webview GPU/runtime diagnostics (`--webview-diagnostics`). Returns the
/// evidence needed to attribute rendering problems to a GPU or occlusion
/// source: the occlusion state and the open-video count. Synchronous IIFE —
/// the eval callback receives the JSON string directly.
const WEBVIEW_DIAGNOSTICS_JS: &str = r#"(function(){
    var videos = document.querySelectorAll('video');
    var playing = 0;
    for (var i = 0; i < videos.length; i++) { if (!videos[i].paused) playing++; }
    // The page cannot read Chromium's internal feature list; h264 decode
    // support is the proxy for a functioning media/GPU stack.
    var probe = document.createElement('video');
    var canH264 = probe.canPlayType('video/mp4; codecs="avc1.42E01E"');
    return JSON.stringify({
        url: location.href,
        visibility: document.visibilityState,
        hidden: document.hidden,
        videos: videos.length,
        playing: playing,
        h264Decode: canH264 ? 'supported' : 'unsupported'
    });
})()"#;

/// JS that returns the current page-state diagnostics (for re-checks).
/// NOTE: must be an IIFE — WebView2's ExecuteScript rejects top-level `return`.
const REPORT_JS: &str = r#"(function(){
    // Pick the AUDIBLE video: the tools' active video, else the first
    // currently-playing one, else the first video element. Sampling only the
    // first element was misleading — X preloads neighbor videos, and the
    // first element may not be the one that is actually playing.
    var _pickVideo = function() {
        var v = (window.__xnowActiveVideo && window.__xnowActiveVideo()) || null;
        if (!v) {
            var vs = document.querySelectorAll('video');
            for (var i = 0; i < vs.length; i++) { if (!vs[i].paused) { v = vs[i]; break; } }
            v = v || vs[0] || null;
        }
        return v;
    };
    return JSON.stringify({
        url: location.href,
        title: document.title,
        ready: document.readyState,
        hasPause: typeof window.__onWindowHidden,
        hasResume: typeof window.__resumeIfNeeded,
        hasReport: typeof window.__xnowPauseReport,
        hasToast: typeof window.showToast,
        hasBridge: typeof (window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke),
        media: document.querySelectorAll('video, audio').length,
        mediaMuted: (function(){ var v = _pickVideo(); return v ? v.muted : null; })(),
        mediaVolume: (function(){ var v = _pickVideo(); return v ? v.volume : null; })(),
        mediaPaused: (function(){ var v = _pickVideo(); return v ? v.paused : null; })()
    });
})()"#;

/// Pause playback when the window becomes hidden/minimized. Layered:
/// page-side pause (in `__onWindowHidden`), then WebView2 sleep once JS finishes
/// pausing (so `TrySuspend` cannot freeze the renderer before `__onWindowHidden` runs),
/// plus a hard mute of this app's Windows audio sessions as a guarantee.
fn pause_media_for_hidden(w: &tauri::WebviewWindow) {
    let (pause, sleep) = settings::read(|s| (s.pause_on_minimize, s.sleep_on_minimize));
    if pause {
        let w_sleep = w.clone();
        let _ = w.eval_with_callback(PAUSE_JS, move |report| {
            eprintln!("[X-Now] Watchdog pause report: {}", report);
            #[cfg(windows)]
            if sleep
                && is_window_hidden_state(w_sleep.is_minimized().ok(), w_sleep.is_visible().ok())
            {
                set_page_sleep(&w_sleep, true);
            }
            #[cfg(not(windows))]
            let _ = (&w_sleep, sleep);
        });
        if WEBVIEW_DIAGNOSTICS.load(Ordering::Relaxed)
            && !PAUSE_RECHECK_IN_FLIGHT.swap(true, Ordering::Relaxed)
        {
            let w2 = w.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(2500));
                let _ = w2.eval_with_callback(REPORT_JS, |report| {
                    eprintln!("[X-Now] Watchdog recheck: {}", report);
                });
                PAUSE_RECHECK_IN_FLIGHT.store(false, Ordering::Relaxed);
            });
        }
    } else {
        #[cfg(windows)]
        if sleep {
            set_page_sleep(w, true);
        }
    }
}

/// Put the page to sleep or wake it. `with_webview` runs the COM calls on the
/// UI thread that owns the WebView2 controller.
#[cfg(windows)]
fn set_page_sleep(w: &tauri::WebviewWindow, sleeping: bool) {
    let window = w.clone();
    let _ = w.with_webview(move |webview| {
        // The window may have come back while this was queued; a sleeping page
        // in a visible window would look frozen.
        let hidden = is_window_hidden_state(window.is_minimized().ok(), window.is_visible().ok());
        if hidden || !sleeping {
            webview_sleep::set_sleeping(&webview, sleeping);
        }
    });
}

/// Sets the large window icon. `.icon(...)` sets only the small one, so Task Manager
/// found no big icon and showed a blank tile. Uses the exe's own icon group (ID 32512).
#[cfg(windows)]
fn set_big_window_icon(window: &tauri::WebviewWindow) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HINSTANCE, LPARAM, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{LoadIconW, SendMessageW, ICON_BIG, WM_SETICON};

    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    unsafe {
        let Ok(module) = GetModuleHandleW(PCWSTR::null()) else {
            return;
        };
        let Ok(icon) = LoadIconW(Some(HINSTANCE(module.0)), PCWSTR(32512 as *const u16)) else {
            return;
        };
        SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(LPARAM(icon.0 as isize)),
        );
    }
}

/// Resume playback when the window becomes visible again.
fn resume_media_for_visible(w: &tauri::WebviewWindow) {
    // Wake the page first, so the resume script runs in a live renderer.
    #[cfg(windows)]
    set_page_sleep(w, false);
    let _ = w.eval("if (window.__resumeIfNeeded) window.__resumeIfNeeded();");
    if WEBVIEW_DIAGNOSTICS.load(Ordering::Relaxed) {
        let _ = w.eval_with_callback(REPORT_JS, |report| {
            eprintln!("[X-Now] Watchdog visible report: {}", report);
        });
    }
}

/// Playback watchdog for the X window.
///
/// Some WebView2/WebKit builds never fire `visibilitychange` (or a resize
/// event) for a minimized window, so the page would keep playing audio in the
/// background. This thread checks the REAL window state and drives the page
/// helpers on every hidden/visible transition. Idle-aware: it sleeps on a
/// condvar that window events wake immediately (restore, focus, resize,
/// close, tray show/hide), so the reaction to a state change is instant while
/// the steady-state cost is ONE timer wakeup per 5 s (~6× fewer OS wakeups
/// than the old blind 800 ms poll) and the page eval still only runs on a
/// state CHANGE.
fn watch_x_window(w: tauri::WebviewWindow) {
    let _guard = WatchdogGuard;
    let state_hidden = || is_window_hidden_state(w.is_minimized().ok(), w.is_visible().ok());
    // A new page is awake, so a window that starts hidden still gets its pause
    // and sleep, once the first page has loaded.
    let mut last_hidden = false;
    // Last audio reconcile: (hidden state, when). Re-run on every hidden change
    // and periodically (5s while hidden, 15s while visible) so new sessions are caught
    // without taking an OS process snapshot every 5s while idle.
    #[cfg(windows)]
    let mut audio_synced: Option<(bool, std::time::Instant)> = None;
    #[cfg(windows)]
    const VISIBLE_AUDIO_RECONCILE: std::time::Duration = std::time::Duration::from_secs(15);
    let mut startup_ticks = 0u32;
    let mut startup_reported = false;
    loop {
        let pending_guard = WATCHDOG_WAKE
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let (mut pending_guard, _timeout) = WATCHDOG_WAKE
            .1
            .wait_timeout_while(pending_guard, HIDDEN_POLL, |flag| !*flag)
            .unwrap_or_else(|error| error.into_inner());
        *pending_guard = false;
        drop(pending_guard);

        if w.app_handle().get_webview_window(X_WINDOW_LABEL).is_none() {
            break;
        }

        let hidden = state_hidden();
        #[cfg(windows)]
        {
            let interval = if hidden {
                HIDDEN_POLL
            } else {
                VISIBLE_AUDIO_RECONCILE
            };
            let due = match audio_synced {
                Some((was_hidden, at)) => was_hidden != hidden || at.elapsed() >= interval,
                None => true,
            };
            if due {
                let mute = hidden && settings::read(|s| s.mute_on_minimize);
                let mode = if mute {
                    audio::Mode::Hidden
                } else {
                    audio::Mode::Visible
                };
                audio::sync(mode);
                audio_synced = Some((hidden, std::time::Instant::now()));
            }
        }
        if hidden && !last_hidden && !PAGE_LOADED.load(Ordering::Relaxed) {
            continue;
        }
        if hidden && !last_hidden {
            eprintln!("[X-Now] Watchdog: window hidden -> pausing media");
            if WEBVIEW_DIAGNOSTICS.load(Ordering::Relaxed) {
                let _ = w.eval_with_callback(WEBVIEW_DIAGNOSTICS_JS, |report| {
                    eprintln!("[X-Now] Webview diagnostics (hidden): {}", report);
                });
            }
            pause_media_for_hidden(&w);
        } else if !hidden && last_hidden {
            eprintln!("[X-Now] Watchdog: window visible -> resuming media");
            if WEBVIEW_DIAGNOSTICS.load(Ordering::Relaxed) {
                let _ = w.eval_with_callback(WEBVIEW_DIAGNOSTICS_JS, |report| {
                    eprintln!("[X-Now] Webview diagnostics (visible): {}", report);
                });
            }
            resume_media_for_visible(&w);
        }
        last_hidden = hidden;
        if !startup_reported {
            if hidden {
                startup_reported = true;
            } else {
                startup_ticks += 1;
                if startup_ticks >= 4 {
                    startup_reported = true;
                    if WEBVIEW_DIAGNOSTICS.load(Ordering::Relaxed) {
                        let _ = w.eval_with_callback(REPORT_JS, |report| {
                            eprintln!("[X-Now] Watchdog startup report: {}", report);
                        });
                        #[cfg(windows)]
                        audio::report_audio_state();
                        let _ = w.eval_with_callback(WEBVIEW_DIAGNOSTICS_JS, |report| {
                            eprintln!("[X-Now] Webview diagnostics (startup): {}", report);
                        });
                    }
                }
            }
        }
    }
}

/// Brings a window back from the tray, the taskbar or behind other windows.
pub(crate) fn bring_to_front(window: &tauri::WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    wake_watchdog();
}

/// A new page starts without X-Now's window buttons. If it never draws them (an
/// error page, no network), the system frame comes back so the window can still
/// be moved and closed. `window_control` removes it again.
fn guard_window_frame(window: &tauri::WebviewWindow) {
    FRAME_READY.store(false, Ordering::Relaxed);
    let load = PAGE_LOADS.fetch_add(1, Ordering::Relaxed) + 1;
    let window = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FRAME_FALLBACK);
        if PAGE_LOADS.load(Ordering::Relaxed) == load && !FRAME_READY.load(Ordering::Relaxed) {
            let _ = window.set_decorations(true);
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowAction {
    Minimize,
    ToggleMaximize,
    IsMaximized,
    Close,
    Drag,
}

impl WindowAction {
    fn parse(action: &str) -> Option<Self> {
        Some(match action {
            "minimize" => Self::Minimize,
            "toggle_maximize" => Self::ToggleMaximize,
            "is_maximized" => Self::IsMaximized,
            "close" => Self::Close,
            "drag" => Self::Drag,
            _ => return None,
        })
    }
}

/// The title bar buttons drawn by `x-frame.js`. Acts on the calling window only
/// and returns whether it is maximized.
#[tauri::command]
fn window_control(window: tauri::WebviewWindow, action: String) -> Result<bool, String> {
    let action =
        WindowAction::parse(&action).ok_or_else(|| format!("unknown window action: {action}"))?;
    if window.label() == X_WINDOW_LABEL && !FRAME_READY.swap(true, Ordering::Relaxed) {
        let _ = window.set_decorations(!settings::read(|s| s.borderless));
    }
    let maximized = window.is_maximized().unwrap_or(false);
    match action {
        WindowAction::Minimize => window.minimize(),
        WindowAction::ToggleMaximize if maximized => window.unmaximize(),
        WindowAction::ToggleMaximize => window.maximize(),
        WindowAction::IsMaximized => Ok(()),
        // Goes through CloseRequested, which applies "Hide to tray on close".
        WindowAction::Close => window.close(),
        WindowAction::Drag => window.start_dragging(),
    }
    .map_err(|error| error.to_string())?;
    Ok(maximized != (action == WindowAction::ToggleMaximize))
}

pub fn launch_x_internal(app: &AppHandle, start_minimized: bool) -> Result<(), String> {
    let profile_data_dir = x_data_directory(app)?;
    fs::create_dir_all(&profile_data_dir).map_err(|error| error.to_string())?;

    if let Some(window) = app.get_webview_window(X_WINDOW_LABEL) {
        // Autostart (`--minimized`) never pops a window over the user's work.
        if !start_minimized {
            bring_to_front(&window);
        }
        return Ok(());
    }

    // Per-launch webview workarounds + diagnostics (--webview-* / XNOW_WEBVIEW_ARGS).
    let launch_config = resolve_launch_config(std::env::args());
    WEBVIEW_DIAGNOSTICS.store(launch_config.webview_diagnostics, Ordering::Relaxed);
    eprintln!(
        "[X-Now] Launch config: webview_args=\"{}\" dark_background={} diagnostics={}",
        launch_config.webview_args,
        launch_config.dark_background,
        launch_config.webview_diagnostics
    );

    let browser_app = app.clone();
    let navigation_app = app.clone();
    let popup_app = app.clone();

    // HD window icon (48x48, rendered from the icon.png master): tauri's
    // default window icon decodes the .ico's LARGEST frame (256x256) and
    // Windows downscales it for the title bar and taskbar — that is the
    // blur. A purpose-made 48px render stays crisp across DPI scales
    // (taskbar is 32px at 100% DPI, 48px at 150%).
    let window_icon =
        tauri::image::Image::from_bytes(include_bytes!("../../icons/system_tray/tray-48x48.png"))
            .map_err(|error| error.to_string())?;

    // Signed-in handle cache for the titlebar (TikTok-Now pattern): X's SPA
    // overwrites `document.title` on route changes / unread counts, so the
    // native title is re-applied from this cache whenever the page title
    // changes to anything else.
    let username_cache: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let cache_for_title = username_cache.clone();
    let last_applied_title: Arc<Mutex<String>> = Arc::new(Mutex::new(String::from("X-Now")));
    let title_guard = last_applied_title.clone();
    let start_visible_now = !start_minimized && cfg!(target_os = "linux");
    let initial = settings::get();
    // Shows the window once, as soon as X's own colour is known, the page has
    // loaded, or REVEAL_FALLBACK has passed.
    let shown = Arc::new(AtomicBool::new(start_minimized || start_visible_now));
    let reveal = move |window: &tauri::WebviewWindow| {
        if !shown.swap(true, Ordering::Relaxed) {
            let _ = window.show();
            let _ = window.set_focus();
            wake_watchdog();
        }
    };
    let reveal_on_colour = reveal.clone();
    let reveal_on_load = reveal.clone();
    let window = WebviewWindowBuilder::new(
        app,
        X_WINDOW_LABEL,
        WebviewUrl::External("https://x.com/".parse().unwrap()),
    )
    .title("X-Now")
    .inner_size(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT)
    .min_inner_size(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
    .resizable(true)
    .center()
    // Built hidden on Windows/macOS and shown by `reveal`; on Linux/Wayland,
    // creating a hidden GTK window and calling show() later can freeze input.
    .visible(start_visible_now)
    .decorations(!initial.borderless)
    // Frames the webview has not painted yet (launch, heavy video churn) show
    // this colour, so it starts as X's own from the last run. The page tools
    // then report the real theme background (XNOWBG:r,g,b) and it stays in
    // step. --webview-default restores the stock white start.
    .background_color(launch_background(
        initial
            .page_background
            .filter(|_| launch_config.dark_background),
        false,
    ))
    .icon(window_icon)
    .expect("X-Now bundled window icon is invalid")
    .data_directory(profile_data_dir)
    // Occlusion-tracker + video-overlay hardening, per-launch overridable
    // (see DEFAULT_WEBVIEW_BROWSER_ARGS / resolve_launch_config docs).
    .additional_browser_args(&launch_config.webview_args)
    .initialization_script(&helper_script())
    // ── OAuth popup manager & external-link router ─────────────────────────
    // X's Google/Apple sign-in opens `target=_blank` popups (accounts.google.com
    // / appleid.apple.com) that relay the token back to x.com via postMessage.
    // They MUST open as managed in-app windows — an external browser breaks the
    // relay. Everything else that opens a new window goes to the OS browser.
    .on_new_window(move |url, features| {
        let kind = classify_new_window(&url);

        if kind == NewWindow::SignIn {
            // Signed in, away from the sign-in pages: not a sign-in.
            if is_signed_in() && !on_auth_page(&popup_app) {
                return NewWindowResponse::Deny;
            }
            #[cfg(target_os = "linux")]
            {
                let _ = features;
                eprintln!(
                    "[X-Now] Blocked WebKitGTK OAuth popup ({}); use in-window X sign-in",
                    url
                );
                return NewWindowResponse::Deny;
            }
            #[cfg(target_os = "macos")]
            {
                let _ = features;
                eprintln!("[X-Now] Allowing related-view OAuth login popup: {}", url);
                NewWindowResponse::Allow
            }
            #[cfg(windows)]
            {
                let label = format!("popup-{}", POPUP_COUNTER.fetch_add(1, Ordering::Relaxed));
                eprintln!("[X-Now] Intercepted OAuth login window: {}", url);

                let (w, h) = features
                    .size()
                    .map(|s| (s.width as f64, s.height as f64))
                    .unwrap_or((540.0, 700.0));

                let env = features.opener().environment.clone();

                let blank = url.as_str() == "about:blank";
                let finished = AtomicBool::new(false);
                let main = popup_app.get_webview_window(X_WINDOW_LABEL);
                let (w, h) = (w.max(500.0), h.max(600.0));
                let mut builder =
                    WebviewWindowBuilder::new(&popup_app, label, WebviewUrl::External(url.clone()))
                        .title("X-Now — Sign in")
                        .inner_size(w, h)
                        .center()
                        .background_color(launch_background(
                            None,
                            main.as_ref().is_some_and(os_is_dark),
                        ))
                        .on_page_load(move |popup, payload| {
                            let on_x = is_x_host(payload.url().host_str().unwrap_or(""));
                            if on_x
                                && payload.event() == PageLoadEvent::Finished
                                && !finished.swap(true, Ordering::Relaxed)
                            {
                                finish_sign_in_popup(popup);
                            }
                        })
                        .with_environment(env);
                // Over the main window, on whichever monitor that is.
                if let Some((position, size, scale)) = main.as_ref().and_then(|main| {
                    Some((
                        main.outer_position().ok()?,
                        main.outer_size().ok()?,
                        main.scale_factor().ok()?,
                    ))
                }) {
                    let position = position.to_logical::<f64>(scale);
                    let size = size.to_logical::<f64>(scale);
                    builder = builder.position(
                        position.x + (size.width - w) / 2.0,
                        position.y + ((size.height - h) / 2.0).max(0.0),
                    );
                }

                match builder.build() {
                    Ok(popup) => {
                        if blank {
                            // A window opened blank that nothing navigates would stay as an empty stray window.
                            let stray = popup.clone();
                            std::thread::spawn(move || {
                                std::thread::sleep(std::time::Duration::from_secs(15));
                                if stray.url().map_or(true, |u| u.as_str() == "about:blank") {
                                    let _ = stray.close();
                                }
                            });
                        }
                        NewWindowResponse::Create { window: popup }
                    }
                    Err(error) => {
                        eprintln!("[X-Now] Could not open the sign-in window: {error}");
                        NewWindowResponse::Allow
                    }
                }
            }
        } else if kind == NewWindow::MainWindow {
            eprintln!("[X-Now] Sign-in page opened in the main window ({})", url);
            let app = popup_app.clone();
            let target = url.clone();
            std::thread::spawn(move || {
                if let Some(main) = app.get_webview_window(X_WINDOW_LABEL) {
                    let _ = main.navigate(target);
                }
            });
            NewWindowResponse::Deny
        } else if kind == NewWindow::External {
            eprintln!(
                "[X-Now] External hyperlink in new window ({}), launching OS default browser...",
                url
            );
            if let Err(error) = open_external_url(browser_app.clone(), url.to_string()) {
                eprintln!("[X-Now] Could not open the link in the OS browser: {error}");
            }
            NewWindowResponse::Deny
        } else {
            #[cfg(target_os = "linux")]
            {
                let app = popup_app.clone();
                let target = url.clone();
                std::thread::spawn(move || {
                    if let Some(main) = app.get_webview_window(X_WINDOW_LABEL) {
                        let _ = main.navigate(target);
                    }
                });
                return NewWindowResponse::Deny;
            }
            #[cfg(not(target_os = "linux"))]
            NewWindowResponse::Allow
        }
    })
    .on_navigation(move |url| {
        if is_allowed_in_page_navigation(&url) {
            return true;
        }
        // Same-window navigation to anything outside X (e.g. a redirect to an
        // external site) is routed to the OS default browser instead.
        eprintln!(
            "[X-Now] External link intercepted ({}), opening in OS default browser...",
            url
        );
        let _ = open_external_url(navigation_app.clone(), url.to_string());
        false
    })
    // ── Titlebar Username & OAuth Popup Sweeper ────────────────────────────
    // The tools script sets `document.title` to `XNOW:<handle>` when the
    // signed-in profile link appears, and to `XNOWOUT:` when it has been gone
    // for a while. Two jobs happen here:
    //  1. Surface the handle as "X-Now (@handle)" in the native titlebar.
    //  2. Close the sign-in popups once a sign-in completes (signed out ->
    //     signed in). X's Google sign-in (GIS) can leave its popup on
    //     accounts.google.com forever, so the popup never closes itself.
    .on_document_title_changed(move |window, page_title| {
        let app = window.app_handle().clone();
        let sync_cached_title = |win: &tauri::WebviewWindow| {
            let cached = cache_for_title
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let desired = cached.map_or_else(|| "X-Now".to_string(), |u| format!("X-Now (@{u})"));
            let mut last = title_guard.lock().unwrap_or_else(|e| e.into_inner());
            if *last != desired && win.set_title(&desired).is_ok() {
                *last = desired;
            }
        };

        // Theme channel: the page tools ping `XNOWBG:r,g,b` when the theme's
        // real background color is known/changes.
        if let Some(rgb) = page_title.strip_prefix("XNOWBG:") {
            apply_page_theme_background(&window, rgb);
            reveal_on_colour(&window);
            sync_cached_title(&window);
            return;
        }
        // Diagnostic channels: restore the native title immediately so payloads
        // never linger in the titlebar.
        if let Some(reason) = page_title.strip_prefix("XNOWERR:") {
            eprintln!("[X-Now] Media-save failure reported by page: {}", reason);
            sync_cached_title(&window);
            return;
        }
        if let Some(summary) = page_title.strip_prefix("XNOWLOG:") {
            eprintln!("[X-Now] Media-save diagnostics: {}", summary);
            sync_cached_title(&window);
            return;
        }
        if page_title == "XNOWOUT:" {
            report_session(false);
            eprintln!("[X-Now] Page reports signed out");
            *cache_for_title.lock().unwrap_or_else(|e| e.into_inner()) = None;
            sync_cached_title(&window);
            return;
        }
        if let Some(user) = page_title.strip_prefix("XNOW:") {
            let user = user.trim().to_string();
            let is_pure_numeric = !user.is_empty() && user.chars().all(|c| c.is_ascii_digit());

            if !user.is_empty() && !is_pure_numeric {
                *cache_for_title.lock().unwrap_or_else(|e| e.into_inner()) = Some(user.clone());
            }

            // Only a completed sign-in closes the sign-in popups. A reload, or a
            // popup opened while already signed in, must leave them open.
            if report_session(!user.is_empty()) {
                let popup_labels: Vec<String> = app
                    .webview_windows()
                    .keys()
                    .filter(|label| label.starts_with("popup-"))
                    .cloned()
                    .collect();
                for label in popup_labels {
                    eprintln!("[X-Now] Login detected — closing popup window '{}'", label);
                    if let Some(popup) = app.get_webview_window(&label) {
                        let _ = popup.close();
                    }
                }
            }

            sync_cached_title(&window);
        } else {
            // X's SPA overwrote the page title (route change, unread count…):
            // re-apply the cached signed-in handle so the titlebar stays put.
            sync_cached_title(&window);
        }
    })
    .on_page_load(move |window, payload| match payload.event() {
        PageLoadEvent::Started => guard_window_frame(&window),
        PageLoadEvent::Finished => {
            reveal_on_load(&window);
            PAGE_LOADED.store(true, Ordering::Relaxed);
            wake_watchdog();
        }
    })
    .build()
    .map_err(|error| error.to_string())?;

    if initial.page_background.is_none() && launch_config.dark_background && os_is_dark(&window) {
        let _ = window.set_background_color(Some(launch_background(None, true)));
    }
    fit_window_to_work_area_on_monitor(
        &window,
        None,
        (DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT),
    );
    #[cfg(windows)]
    let _ = window.with_webview(|webview| webview_sleep::block_app_links(&webview));

    if initial.zoom_percent != 100 {
        let _ = window.set_zoom(initial.zoom_percent as f64 / 100.0);
    }
    if initial.always_on_top {
        let _ = window.set_always_on_top(true);
    }
    #[cfg(windows)]
    set_big_window_icon(&window);

    let waiting = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(REVEAL_FALLBACK);
        reveal(&waiting);
    });

    // Start the playback watchdog exactly once for this window. It polls the
    // REAL window state (minimized/visible) and applies the layered pause /
    // resume on transitions, plus the Windows session unmute retry.
    if !WATCHDOG_STARTED.swap(true, Ordering::Relaxed) {
        let w = window.clone();
        std::thread::spawn(move || watch_x_window(w));
    }

    Ok(())
}

#[tauri::command]
fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    if !is_safe_http_url(&url) {
        return Err("Only safe HTTP(S) URLs can be opened externally.".to_string());
    }

    app.shell()
        .open(url, None)
        .map_err(|error| error.to_string())
}

/// Downloads base directory: the OS download folder, with graceful fallbacks
/// (documents, then home) so media saving never fails on exotic setups.
fn download_base_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let paths = app.path();
    paths
        .download_dir()
        .or_else(|_| paths.document_dir())
        .or_else(|_| paths.home_dir())
        .map_err(|error| error.to_string())
}

/// Saved settings plus the autostart state, which the autostart plugin owns and
/// settings.json therefore does not store.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    #[serde(flatten)]
    settings: settings::Settings,
    launch_at_login: bool,
}

fn settings_view(app: &AppHandle) -> SettingsView {
    use tauri_plugin_autostart::ManagerExt;
    SettingsView {
        settings: settings::get(),
        launch_at_login: app.autolaunch().is_enabled().unwrap_or(false),
    }
}

/// Applies what a settings change touches outside the page: window flags, zoom,
/// the tray checkmarks, and the open page so its panel stays in step.
pub(crate) fn apply_settings_change(
    app: &AppHandle,
    before: &settings::Settings,
    after: &settings::Settings,
) {
    if let Some(window) = app.get_webview_window(X_WINDOW_LABEL) {
        if before.always_on_top != after.always_on_top {
            let _ = window.set_always_on_top(after.always_on_top);
        }
        if before.zoom_percent != after.zoom_percent {
            let _ = window.set_zoom(after.zoom_percent as f64 / 100.0);
        }
        let _ = window.eval("if (window.__xnowSettingsChanged) window.__xnowSettingsChanged();");
    }
    if before.borderless != after.borderless {
        for label in [X_WINDOW_LABEL, DOWNLOADER_WINDOW_LABEL] {
            if let Some(window) = app.get_webview_window(label) {
                let _ = window.set_decorations(!after.borderless);
                let _ = window.eval(&format!(
                    "if (window.__xnowSetFrame) window.__xnowSetFrame({});",
                    after.borderless
                ));
            }
        }
    }
    tray::sync_checks(app);
}

/// Native-side change (the tray): mutate, then apply.
pub(crate) fn change_settings(app: &AppHandle, change: impl FnOnce(&mut settings::Settings)) {
    let before = settings::get();
    let after = settings::mutate(change);
    apply_settings_change(app, &before, &after);
}

#[tauri::command]
fn get_settings(app: AppHandle) -> SettingsView {
    settings_view(&app)
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    patch: serde_json::Map<String, serde_json::Value>,
) -> Result<SettingsView, String> {
    // Startup registration is system configuration. The page is a remote origin,
    // so only the native tray may change it.
    if patch.contains_key("launchAtLogin") {
        return Err("Change launch at login from the X-Now tray menu.".to_string());
    }
    let before = settings::get();
    let after = settings::update(&patch)?;
    apply_settings_change(&app, &before, &after);
    Ok(settings_view(&app))
}

/// Opens the folder of a file X-Now saved. Only paths in the recorded history
/// are accepted, so the page cannot open arbitrary folders.
#[tauri::command]
fn open_saved_folder(app: AppHandle, path: String) -> Result<(), String> {
    if !settings::is_recorded_path(&path) {
        return Err("That file is not in X-Now's saved media list.".to_string());
    }
    let folder = std::path::Path::new(&path)
        .parent()
        .ok_or("The saved file has no folder.")?;
    app.shell()
        .open(folder.to_string_lossy().into_owned(), None)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn prepare_download_folder(app: AppHandle) -> Result<String, String> {
    let download_dir = download_base_dir(&app)?.join("X-Now");
    fs::create_dir_all(&download_dir).map_err(|error| error.to_string())?;
    Ok(download_dir.to_string_lossy().into_owned())
}

/// Image extension from the file's magic bytes. X serves jpg, png, webp, avif,
/// heic and gif variants, so the saved name must follow the bytes, not the URL.
fn sniff_image_extension(head: &[u8]) -> &'static str {
    if head.starts_with(&[0x89, b'P', b'N', b'G']) {
        "png"
    } else if head.starts_with(b"GIF8") {
        "gif"
    } else if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        "webp"
    } else if head.len() >= 12 && &head[4..8] == b"ftyp" {
        match &head[8..12] {
            b"avif" | b"avis" => "avif",
            b"heic" | b"heix" | b"mif1" | b"msf1" => "heic",
            _ => "jpg",
        }
    } else if head.starts_with(b"BM") {
        "bmp"
    } else {
        "jpg"
    }
}

/// `stem.ext`, or `stem-2.ext` and so on when that name is taken.
fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut candidate = dir.join(format!("{stem}.{ext}"));
    let mut n = 2u32;
    while candidate.exists() && n < 10_000 {
        candidate = dir.join(format!("{stem}-{n}.{ext}"));
        n += 1;
    }
    candidate
}

fn sniff_file_extension(path: &Path) -> &'static str {
    let mut head = [0_u8; 16];
    let read = fs::File::open(path)
        .and_then(|mut file| file.read(&mut head))
        .unwrap_or(0);
    sniff_image_extension(&head[..read])
}

/// Renames a saved image to match its bytes, because the server may ignore
/// `?format=`. Never overwrites another file.
fn rename_to_sniffed_extension(target_path: &Path) -> PathBuf {
    let real_ext = sniff_file_extension(target_path);
    if target_path.extension().is_some_and(|ext| ext == real_ext) {
        return target_path.to_path_buf();
    }
    let dir = target_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = target_path.file_stem().and_then(|s| s.to_str());
    let renamed = unique_path(dir, stem.unwrap_or("X-Now"), real_ext);
    match fs::rename(target_path, &renamed) {
        Ok(()) => renamed,
        Err(_) => target_path.to_path_buf(),
    }
}

fn media_target_path(app: &AppHandle, extension: &str) -> Result<PathBuf, String> {
    let is_video = extension == "mp4";
    let download_dir = download_base_dir(app)?.join("X-Now");
    fs::create_dir_all(&download_dir).map_err(|error| error.to_string())?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_millis();
    Ok(download_dir.join(format!(
        "X-Now-{}-{timestamp}.{extension}",
        if is_video { "Video" } else { "Image" }
    )))
}

fn validate_mp4_file(path: &Path) -> Result<(), String> {
    let mut file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut header = [0_u8; 8];
    file.read_exact(&mut header).map_err(|_| {
        "The downloaded video was only a media fragment, not a complete MP4.".to_string()
    })?;
    if &header[4..8] != b"ftyp" {
        return Err(
            "The downloaded video was only a media fragment, not a complete MP4.".to_string(),
        );
    }
    Ok(())
}

#[tauri::command]
async fn download_media(
    app: AppHandle,
    url: String,
    media_type: String,
    referer: Option<String>,
) -> Result<String, String> {
    if !is_safe_http_url(&url) {
        return Err("X did not provide a downloadable HTTP(S) media URL.".to_string());
    }
    if !is_x_media_url(&url) {
        return Err("This media is not hosted by X, so X-Now will not download it.".to_string());
    }

    let is_video = media_type.eq_ignore_ascii_case("video");
    let target_path = media_target_path(&app, if is_video { "mp4" } else { "jpg" })?;
    let referer = referer
        .filter(|value| is_safe_http_url(value))
        .unwrap_or_else(|| "https://x.com/".to_string());

    tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        let bytes_len =
            match downloader::curl_download_file(&url, &referer, &target_path, &|_, _| {}) {
                Ok(len) => len,
                Err(err) => {
                    eprintln!(
                        "[X-Now] download_media failed: url={} target={} err={}",
                        url,
                        target_path.display(),
                        err
                    );
                    return Err(err);
                }
            };
        if media_type.eq_ignore_ascii_case("video") {
            if let Err(error) = validate_mp4_file(&target_path) {
                let _ = fs::remove_file(&target_path);
                return Err(error);
            }
        }

        // The URL's format is not reliable: rename images to match their bytes.
        let final_path = if media_type.eq_ignore_ascii_case("video") {
            target_path
        } else {
            rename_to_sniffed_extension(&target_path)
        };

        eprintln!(
            "[X-Now] download_media OK: {} bytes -> {} <- {}",
            bytes_len,
            final_path.display(),
            url
        );
        let saved = final_path.to_string_lossy().into_owned();
        settings::record_save(if is_video { "video" } else { "image" }, &saved);
        Ok(saved)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn save_media_bytes(
    app: AppHandle,
    data: Vec<u8>,
    media_type: String,
) -> Result<String, String> {
    if data.is_empty() {
        return Err("X returned an empty media response.".to_string());
    }

    let extension = if media_type.eq_ignore_ascii_case("video") {
        "mp4"
    } else {
        sniff_image_extension(&data)
    };
    let target_path = media_target_path(&app, extension)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        if media_type.eq_ignore_ascii_case("video") && data.len() < 8 {
            return Err(
                "The downloaded video was only a media fragment, not a complete MP4.".to_string(),
            );
        }
        if media_type.eq_ignore_ascii_case("video") && &data[4..8] != b"ftyp" {
            return Err(
                "The downloaded video was only a media fragment, not a complete MP4.".to_string(),
            );
        }
        fs::write(&target_path, data).map_err(|error| error.to_string())?;
        let metadata = fs::metadata(&target_path).map_err(|error| error.to_string())?;
        if metadata.len() == 0 {
            let _ = fs::remove_file(&target_path);
            return Err("The saved media file was empty.".to_string());
        }
        eprintln!(
            "[X-Now] save_media_bytes OK: {} bytes -> {}",
            metadata.len(),
            target_path.display()
        );
        let saved = target_path.to_string_lossy().into_owned();
        let kind = if media_type.eq_ignore_ascii_case("video") {
            "video"
        } else {
            "image"
        };
        settings::record_save(kind, &saved);
        Ok(saved)
    })
    .await
    .map_err(|error| error.to_string())?
}

// ── X-Now Downloader (adapted from IG-Now) ───────────────────────────────────

fn sanitize_path_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == '_');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        String::new()
    } else {
        let capped: String = trimmed.chars().take(80).collect();
        if downloader::is_windows_reserved_stem(&capped) {
            format!("_{capped}")
        } else {
            capped
        }
    }
}

/// The X-Now download folder, or a post's own folder inside it.
fn post_folder(app: &AppHandle, subfolder: Option<&str>) -> Result<PathBuf, String> {
    let mut dir = download_base_dir(app)?.join("X-Now");
    if let Some(sub) = subfolder
        .map(sanitize_path_segment)
        .filter(|s| !s.is_empty())
    {
        dir = dir.join(sub);
    }
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    Ok(dir)
}

fn downloader_target_path(
    app: &AppHandle,
    ext: &str,
    subfolder: Option<&str>,
    file_stem: Option<&str>,
) -> Result<PathBuf, String> {
    let dir = post_folder(app, subfolder)?;
    let stem = file_stem
        .map(sanitize_path_segment)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            format!("X-Now-{ts}")
        });
    Ok(unique_path(&dir, &stem, ext))
}

fn item_slide_stem(base: &str, item_index: usize, item_count: usize) -> String {
    if item_count >= 10 {
        format!("{base}-item-{:02}", item_index + 1)
    } else if item_count > 1 {
        format!("{base}-item-{}", item_index + 1)
    } else {
        base.to_string()
    }
}

type Progress<'a> = &'a dyn Fn(u64, Option<u64>);

/// Downloads one format to `target`, converting where the format needs it.
/// Returns the final path, which can differ in extension.
fn fetch_format(
    kind: &str,
    format: &downloader::VideoFormat,
    referer: &str,
    target: &Path,
    progress: Progress,
) -> Result<PathBuf, String> {
    let url = &format.video_url;
    if url.contains(".m3u8") {
        let ffmpeg =
            downloader::find_ffmpeg_binary().ok_or("Install FFmpeg to save this video stream.")?;
        downloader::download_hls_to_mp4_ffmpeg(&ffmpeg, url, target)?;
    } else if format.ext == "gif" {
        let ffmpeg = downloader::find_ffmpeg_binary().ok_or("Install FFmpeg to save a GIF.")?;
        let source = downloader::unique_temp_media_path("gif-src", "mp4");
        downloader::curl_download_file(url, referer, &source, progress)?;
        let made = downloader::convert_mp4_to_gif_ffmpeg(&ffmpeg, &source, target);
        let _ = fs::remove_file(&source);
        made?;
        return Ok(target.to_path_buf());
    } else {
        downloader::curl_download_file(url, referer, target, progress)?;
    }
    if kind != "image" {
        return match validate_mp4_file(target) {
            Ok(()) => Ok(target.to_path_buf()),
            Err(error) => {
                let _ = fs::remove_file(target);
                Err(error)
            }
        };
    }
    // The server sent another image format than asked for: convert it, or at
    // least give the file its true extension.
    if sniff_file_extension(target) != format.ext {
        if let Some(ffmpeg) = downloader::find_ffmpeg_binary() {
            let source = downloader::unique_temp_media_path("image-src", "tmp");
            if fs::copy(target, &source).is_ok()
                && downloader::convert_image_ffmpeg(&ffmpeg, &source, target).is_ok()
            {
                let _ = fs::remove_file(&source);
                return Ok(target.to_path_buf());
            }
            let _ = fs::remove_file(&source);
        }
    }
    Ok(rename_to_sniffed_extension(target))
}

/// Saves one item, starting with the chosen format. When X refuses that file,
/// the next best one is tried; the second value names it, so the user is told.
fn save_item(
    item: &downloader::MediaItemSpec,
    format_id: Option<&str>,
    dir: &Path,
    stem: &str,
    referer: &str,
    progress: Progress,
) -> Result<(PathBuf, Option<String>), String> {
    let chosen = format_id
        .and_then(|id| item.formats.iter().find(|format| format.id == id))
        .or_else(|| item.formats.first())
        .ok_or_else(|| {
            item.note
                .clone()
                .unwrap_or_else(|| "X offers no file for this item.".to_string())
        })?;
    let others = item.formats.iter().filter(|format| {
        format.id != chosen.id && (item.kind == "image" || format.ext == chosen.ext)
    });
    let mut first_error = None;
    for format in std::iter::once(chosen).chain(others) {
        let target = unique_path(dir, stem, &format.ext);
        match fetch_format(&item.kind, format, referer, &target, progress) {
            Ok(path) => {
                let instead = (format.id != chosen.id).then(|| {
                    format!(
                        "X did not send {}. Saved {} instead.",
                        chosen.label, format.label
                    )
                });
                return Ok((path, instead));
            }
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| "The download failed.".to_string()))
}

fn record_kind(kind: &str) -> &'static str {
    if kind == "image" {
        "image"
    } else {
        "video"
    }
}

#[tauri::command]
fn open_downloads_folder(app: AppHandle) -> Result<(), String> {
    let path = prepare_download_folder(app.clone())?;
    app.shell().open(path, None).map_err(|e| e.to_string())
}

pub fn open_downloader_window_internal(
    app: &AppHandle,
    url: Option<String>,
    payload_json: Option<String>,
    item_hint: Option<String>,
    theme: Option<String>,
) -> Result<(), String> {
    let clean = |text: Option<String>| text.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    // The tray sends no theme; X's own colour from the last report fills in.
    let theme = clean(theme)
        .or_else(|| settings::read(|s| s.page_background).map(|rgb| theme_name(rgb).to_string()));
    let open = downloader::PendingDownloadOpen {
        url: clean(url).unwrap_or_default(),
        payload_json: clean(payload_json),
        item_hint: clean(item_hint),
        theme,
    };
    *app.state::<PendingOpen>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(open);

    let x_monitor = app
        .get_webview_window(X_WINDOW_LABEL)
        .and_then(|w| w.current_monitor().ok().flatten());

    if let Some(window) = app.get_webview_window(DOWNLOADER_WINDOW_LABEL) {
        bring_to_front(&window);
        let _ = window
            .eval("if (window.__xnowLoadDownloaderContext) window.__xnowLoadDownloaderContext();");
        return Ok(());
    }

    let visible_now = cfg!(target_os = "linux");
    let (page_background, borderless) = settings::read(|s| (s.page_background, s.borderless));
    // In the address, so the first frame already has the right colours.
    let start_theme = page_background.map_or("black", theme_name);
    let window = WebviewWindowBuilder::new(
        app,
        DOWNLOADER_WINDOW_LABEL,
        WebviewUrl::App(format!("downloader.html?theme={start_theme}").into()),
    )
    .title("X-Now Downloader")
    .inner_size(DOWNLOADER_WINDOW_WIDTH, DOWNLOADER_WINDOW_HEIGHT)
    .resizable(true)
    .center()
    .visible(visible_now)
    .decorations(!borderless)
    .background_color(launch_background(page_background, true))
    // Shown once its page is drawn, so it never opens as an empty rectangle.
    .on_page_load(|window, payload| {
        if payload.event() == PageLoadEvent::Finished && !window.is_visible().unwrap_or(false) {
            let _ = window.show();
            let _ = window.set_focus();
        }
    })
    .build()
    .map_err(|error| error.to_string())?;
    fit_window_to_work_area_on_monitor(
        &window,
        x_monitor,
        (DOWNLOADER_WINDOW_WIDTH, DOWNLOADER_WINDOW_HEIGHT),
        (DOWNLOADER_MIN_WIDTH, DOWNLOADER_MIN_HEIGHT),
    );
    Ok(())
}

/// What the Downloader window should show when it next asks.
#[derive(Default)]
struct PendingOpen(Mutex<Option<downloader::PendingDownloadOpen>>);

#[tauri::command]
async fn open_downloader_window(
    app: AppHandle,
    url: Option<String>,
    payload_json: Option<String>,
    item_hint: Option<String>,
    theme: Option<String>,
) -> Result<(), String> {
    open_downloader_window_internal(&app, url, payload_json, item_hint, theme)
}

#[tauri::command]
fn take_pending_downloader_context(
    state: tauri::State<'_, PendingOpen>,
) -> Option<downloader::PendingDownloadOpen> {
    state.0.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Closes the hidden window however the lookup ends.
struct ProbeWindow(tauri::WebviewWindow);
impl Drop for ProbeWindow {
    fn drop(&mut self) {
        let _ = self.0.destroy();
    }
}

/// Opens the post in a hidden, silent window with the user's X session, and
/// reads the post data X sends to its own page. Works for any post X would show
/// the user, whether or not it is on screen.
async fn look_up_post(
    app: &AppHandle,
    link: &downloader::PostLink,
    has_ffmpeg: bool,
) -> Result<downloader::Lookup, String> {
    static PROBES: AtomicU32 = AtomicU32::new(0);
    const LIMIT: std::time::Duration = std::time::Duration::from_secs(15);
    let label = format!("x-probe-{}", PROBES.fetch_add(1, Ordering::Relaxed));
    let user = link.username.as_deref().unwrap_or("i");
    let url = Url::parse(&format!("https://x.com/{user}/status/{}", link.id))
        .map_err(|error| error.to_string())?;
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        .title("X-Now")
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        // The same profile needs the same browser arguments as the main window.
        .data_directory(x_data_directory(app)?)
        .additional_browser_args(&resolve_launch_config(std::env::args()).webview_args)
        .initialization_script(include_str!("../../frontend/x-probe.js"))
        .on_navigation(|url| is_allowed_in_page_navigation(url))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()
        .map_err(|error| error.to_string())?;
    #[cfg(windows)]
    let _ = window.with_webview(|webview| webview_sleep::block_app_links(&webview));
    let window = ProbeWindow(window);

    let started = std::time::Instant::now();
    let mut page_answered = false;
    while started.elapsed() < LIMIT {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let tx = Mutex::new(Some(tx));
        let asked = window.0.eval_with_callback(
            "window.__xnowProbe ? window.__xnowProbe() : null",
            move |answer| {
                if let Some(tx) = tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let _ = tx.send(answer);
                }
            },
        );
        asked.map_err(|error| error.to_string())?;
        let wait = std::time::Duration::from_secs(2);
        let Ok(Ok(answer)) = tokio::time::timeout(wait, rx).await else {
            continue;
        };
        let Ok(answers) = serde_json::from_str::<Vec<String>>(&answer) else {
            continue;
        };
        page_answered |= !answers.is_empty();
        if let Some(lookup) = answers
            .iter()
            .find_map(|raw| downloader::extract_post(raw, &link.id, has_ffmpeg))
        {
            return Ok(lookup);
        }
    }
    Err(if page_answered {
        "X did not show this post. Open it in the main window to check that you can see it."
    } else {
        "X did not answer. Check your internet connection, then try again."
    }
    .to_string())
}

/// The post behind a link. `payload_json` is what the page already knew about
/// it: X's own post data answers at once, and what was read off the screen is
/// kept for when X does not answer.
async fn resolve_post(
    app: &AppHandle,
    url: &str,
    payload_json: Option<&str>,
    item_hint: Option<&str>,
) -> Result<downloader::InspectedPost, String> {
    use downloader::Lookup;
    let has_ffmpeg = downloader::find_ffmpeg_binary().is_some();
    let link = downloader::parse_post_link(url)
        .ok_or("That is not a link to an X post. It should look like x.com/name/status/123.")?;
    let known = payload_json.and_then(|raw| downloader::extract_post(raw, &link.id, has_ffmpeg));
    let mut post = if let Some(Lookup::Found(post)) = known {
        post
    } else {
        let on_screen = payload_json
            .and_then(|raw| downloader::post_from_page(raw, has_ffmpeg))
            .filter(|post| post.tweet_id == link.id);
        match (look_up_post(app, &link, has_ffmpeg).await, on_screen) {
            (Ok(Lookup::Found(post)), _) | (_, Some(post)) => post,
            (Ok(Lookup::NoMedia(post)), None) => post,
            (Ok(Lookup::Unavailable(reason)) | Err(reason), None) => return Err(reason),
        }
    };
    post.selected_item = item_hint
        .and_then(|hint| downloader::item_for_hint(&post.items, hint))
        .or(link.item)
        .filter(|index| *index < post.items.len())
        .unwrap_or(0);
    post.file_stem = post_stem(&post);
    Ok(post)
}

fn post_stem(post: &downloader::InspectedPost) -> String {
    downloader::build_source_filename_stem(&post.username, &post.created_at, &post.tweet_id)
}

fn post_referer(post: &downloader::InspectedPost) -> String {
    if is_safe_http_url(&post.post_url) {
        post.post_url.clone()
    } else {
        "https://x.com/".to_string()
    }
}

#[tauri::command]
async fn inspect_x_post(
    app: AppHandle,
    url: String,
    seed_payload_json: Option<String>,
    item_hint: Option<String>,
) -> Result<downloader::InspectedPost, String> {
    resolve_post(
        &app,
        &url,
        seed_payload_json.as_deref(),
        item_hint.as_deref(),
    )
    .await
}

/// "Save video" from the page: finds the best file of the clicked item through
/// its post, because X's player itself exposes only a stream.
#[tauri::command]
async fn save_post_media(
    app: AppHandle,
    url: String,
    payload_json: Option<String>,
    item_hint: Option<String>,
) -> Result<String, String> {
    let post = resolve_post(&app, &url, payload_json.as_deref(), item_hint.as_deref()).await?;
    let index = post.selected_item;
    let outcome =
        download_post_selection(app, post, index, None, "single".to_string(), None).await?;
    outcome
        .saved_paths
        .into_iter()
        .next()
        .ok_or_else(|| "Nothing was saved.".to_string())
}

#[tauri::command]
async fn save_post_text(
    app: AppHandle,
    post: downloader::InspectedPost,
    custom_text: Option<String>,
) -> Result<String, String> {
    let mut post = post;
    if let Some(text) = custom_text {
        post.text = text;
    }
    write_beside(
        &app,
        None,
        &post_stem(&post),
        "txt",
        downloader::format_post_document(&post),
    )
}

/// Writes a small text file into the X-Now folder or a post's own folder.
fn write_beside(
    app: &AppHandle,
    subfolder: Option<&str>,
    stem: &str,
    ext: &str,
    text: String,
) -> Result<String, String> {
    let path = downloader_target_path(app, ext, subfolder, Some(stem))?;
    fs::write(&path, text).map_err(|error| error.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

/// Saves from a post. `mode` is `single`, `audio`, `text` or `bundle` (every
/// item, the text and the details, in a folder of their own).
#[tauri::command]
async fn download_post_selection(
    app: AppHandle,
    post: downloader::InspectedPost,
    item_index: usize,
    format_id: Option<String>,
    mode: String,
    custom_text: Option<String>,
) -> Result<downloader::DownloadOutcome, String> {
    let mut post = post;
    if let Some(text) = custom_text {
        post.text = text;
    }
    let mut outcome = downloader::DownloadOutcome::default();
    if mode == "text" {
        outcome.text_path = Some(save_post_text(app, post, None).await?);
        return Ok(outcome);
    }
    let referer = post_referer(&post);
    let stem = post_stem(&post);
    let count = post.items.len();
    let report = |payload: serde_json::Value| {
        let _ = app.emit_to(DOWNLOADER_WINDOW_LABEL, "downloader-progress", payload);
    };

    if mode == "bundle" {
        let dir = post_folder(&app, Some(&stem))?;
        let mut jobs = tokio::task::JoinSet::new();
        let mut waiting = post.items.clone().into_iter().enumerate();
        let mut results = Vec::with_capacity(count);
        loop {
            while jobs.len() < 4 {
                let Some((index, item)) = waiting.next() else {
                    break;
                };
                let format_id = format_id.clone().filter(|_| index == item_index);
                let item_stem = item_slide_stem(&stem, index, count);
                let (dir, referer) = (dir.clone(), referer.clone());
                jobs.spawn_blocking(move || {
                    let saved = save_item(
                        &item,
                        format_id.as_deref(),
                        &dir,
                        &item_stem,
                        &referer,
                        &|_, _| {},
                    );
                    (index, item.kind, saved)
                });
            }
            let Some(joined) = jobs.join_next().await else {
                break;
            };
            results.push(joined.map_err(|error| error.to_string())?);
            report(serde_json::json!({ "completed": results.len(), "total": count }));
        }
        results.sort_by_key(|(index, _, _)| *index);
        let mut problems = Vec::new();
        for (index, kind, saved) in results {
            match saved {
                Ok((path, instead)) => {
                    let path = path.to_string_lossy().into_owned();
                    settings::record_save(record_kind(&kind), &path);
                    outcome.saved_paths.push(path);
                    problems.extend(instead.map(|text| format!("Item {}: {text}", index + 1)));
                }
                Err(error) => problems.push(format!("Item {}: {error}", index + 1)),
            }
        }
        if outcome.saved_paths.is_empty() {
            // Leaves no empty folder behind; a folder with files in it stays.
            let _ = fs::remove_dir(&dir);
            return Err(if problems.is_empty() {
                "This post has no media to save.".to_string()
            } else {
                problems.join(" ")
            });
        }
        let text = downloader::format_post_document(&post);
        match write_beside(&app, Some(&stem), "post", "txt", text) {
            Ok(path) => outcome.text_path = Some(path),
            Err(error) => problems.push(format!("Post text: {error}")),
        }
        match downloader::build_metadata_json(&post)
            .and_then(|json| write_beside(&app, Some(&stem), "metadata", "json", json))
        {
            Ok(path) => outcome.metadata_path = Some(path),
            Err(error) => problems.push(format!("Post details: {error}")),
        }
        outcome.subfolder = Some(stem);
        outcome.warning = (!problems.is_empty()).then(|| problems.join(" "));
        return Ok(outcome);
    }

    let item = post
        .items
        .get(item_index)
        .cloned()
        .ok_or("This post has no media to save.")?;
    let stem = item_slide_stem(&stem, item_index, count);
    let dir = post_folder(&app, None)?;
    let progress_app = app.clone();
    let progress = move |received: u64, size: Option<u64>| {
        let _ = progress_app.emit_to(
            DOWNLOADER_WINDOW_LABEL,
            "downloader-progress",
            serde_json::json!({ "received": received, "size": size }),
        );
    };
    let kind = item.kind.clone();
    let audio = mode == "audio";
    if audio && kind != "video" {
        return Err("Only videos have sound to save.".to_string());
    }
    let (path, warning) = tauri::async_runtime::spawn_blocking(move || {
        if !audio {
            return save_item(
                &item,
                format_id.as_deref(),
                &dir,
                &stem,
                &referer,
                &progress,
            );
        }
        let ffmpeg =
            downloader::find_ffmpeg_binary().ok_or("Install FFmpeg to save only the sound.")?;
        // The sound is the same in every size, so take the smallest file.
        let smallest = item.formats.last().map(|format| format.id.clone());
        let (video, _) = save_item(
            &item,
            smallest.as_deref(),
            &std::env::temp_dir(),
            &format!("xnow-audio-{stem}"),
            &referer,
            &progress,
        )?;
        let target = unique_path(&dir, &stem, "m4a");
        let made = downloader::extract_audio_aac_m4a_ffmpeg(&ffmpeg, &video, &target);
        let _ = fs::remove_file(&video);
        made.map(|()| (target, None))
    })
    .await
    .map_err(|error| error.to_string())??;
    let path = path.to_string_lossy().into_owned();
    settings::record_save(if audio { "audio" } else { record_kind(&kind) }, &path);
    outcome.saved_paths.push(path);
    outcome.warning = warning;
    Ok(outcome)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(PendingOpen::default())
        // A second launch brings the running window forward instead of starting a
        // second process, which would share the profile and fight over settings.json.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window(X_WINDOW_LABEL) {
                bring_to_front(&window);
            }
        }))
        .plugin(tauri_plugin_shell::init())
        // Launch-on-startup support; the app reads the `--minimized` argument
        // itself and starts hidden to the tray (autostart never pops a window).
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .invoke_handler(tauri::generate_handler![
            open_external_url,
            prepare_download_folder,
            open_downloads_folder,
            download_media,
            save_media_bytes,
            get_settings,
            update_settings,
            open_saved_folder,
            open_downloader_window,
            take_pending_downloader_context,
            inspect_x_post,
            save_post_media,
            download_post_selection,
            save_post_text,
            window_control
        ])
        .setup(|app| {
            // Before the tray: its checkmarks show the saved settings.
            if let Ok(data_dir) = app.path().app_data_dir() {
                settings::init(&data_dir);
                #[cfg(windows)]
                audio::init(&data_dir);
            }
            if let Err(error) = tray::setup_tray(app.handle()) {
                eprintln!("[X-Now] Tray setup failed: {error}");
            }

            // Launch hidden to tray when started by the OS autostart feature.
            let start_minimized = std::env::args().any(|arg| arg == "--minimized");

            if let Err(error) = launch_x_internal(app.handle(), start_minimized) {
                eprintln!("[X-Now] Failed to launch X: {error}");
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                if window.label() != X_WINDOW_LABEL {
                    return;
                }
                if !settings::read(|s| s.close_to_tray) {
                    // Quit outright: an open Downloader would otherwise keep a
                    // windowless app running.
                    window.app_handle().exit(0);
                } else {
                    // Minimal, deterministic close-to-tray: prevent the close
                    // FIRST, pause via a plain eval (no callbacks/threads/COM —
                    // those were observed to race with the OS close processing
                    // and occasionally let the window be destroyed), then hide.
                    // The wake makes the watchdog apply the full layered pause
                    // immediately; the 5 s fallback is the safety net.
                    api.prevent_close();
                    wake_watchdog();
                    if let Some(win) = window.get_webview_window(X_WINDOW_LABEL) {
                        let _ = win.eval("if (window.__onWindowHidden) window.__onWindowHidden();");
                        let _ = win.hide();
                    }
                }
            }
            // Fast path: tao emits Resized(0x0) the moment the window minimizes.
            // Wake the watchdog so the hidden transition (and its layered
            // pause) applies instantly.
            //
            // Deliberately NO direct pause here: during a RESTORE, tao emits
            // Resized events with stale interim sizes, and the is_minimized()
            // probe raced the actual SW_RESTORE — it intermittently still
            // reported true, so the "minimize fast path" PAUSED right after
            // the resume, forcing the video to re-attach its compositor
            // overlay mid-resize. That re-attachment under a moving window
            // geometry is the intermittent black-flash band at restore. The
            // watchdog re-checks state after every wake anyway, and its pause
            // goes through the same page helpers.
            tauri::WindowEvent::Resized(_) => {
                if window.label() == X_WINDOW_LABEL {
                    wake_watchdog();
                }
            }
            tauri::WindowEvent::Focused(focused) => {
                // Restore/focus transitions are what the resume path reacts to;
                // waking here removes any perceptible resume delay.
                if window.label() == X_WINDOW_LABEL {
                    if !focused {
                        tray::note_focus_lost();
                    }
                    wake_watchdog();
                }
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("error while building X-Now")
        .run(|_app, event| {
            if let tauri::RunEvent::Exit = event {
                // Release any audio mutes X-Now holds before the process ends.
                #[cfg(windows)]
                audio::sync(audio::Mode::Release);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn sign_in_providers_open_as_managed_popups() {
        for text in [
            "about:blank",
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=1",
            "https://appleid.apple.com/auth/authorize?response_type=code",
            "https://idmsa.apple.com/IDMSWebAuth/signin",
            "https://login.microsoftonline.com/common/oauth2/authorize",
        ] {
            assert_eq!(classify_new_window(&url(text)), NewWindow::SignIn, "{text}");
        }
    }

    #[test]
    fn lookalike_and_plain_hosts_go_to_the_os_browser() {
        for text in [
            "https://pineapple.com/",
            "https://accounts.google.com.example.net/",
            "https://evilaccounts.google.com/",
            "http://accounts.google.com/",
            "https://example.com/author/bob",
            "https://example.com/login",
        ] {
            assert_eq!(
                classify_new_window(&url(text)),
                NewWindow::External,
                "{text}"
            );
        }
    }

    #[test]
    fn x_login_pages_load_in_the_main_window_and_other_x_pages_are_allowed() {
        assert_eq!(
            classify_new_window(&url("https://x.com/i/flow/login")),
            NewWindow::MainWindow
        );
        assert_eq!(
            classify_new_window(&url("https://twitter.com/login")),
            NewWindow::MainWindow
        );
        assert_eq!(
            classify_new_window(&url("https://x.com/intent/post")),
            NewWindow::Allow
        );
        assert_eq!(
            classify_new_window(&url("https://x.com/home")),
            NewWindow::Allow
        );
    }

    #[test]
    fn auth_pages_are_told_apart_from_the_app() {
        for path in [
            "/",
            "/login",
            "/logout",
            "/i/flow/login",
            "/i/flow/signup",
            "/i/jf/onboarding/web",
            "/account/add",
        ] {
            assert!(
                is_auth_page(&url(&format!("https://x.com{path}"))),
                "{path}"
            );
        }
        for path in ["/home", "/i/bookmarks", "/loginfan"] {
            assert!(
                !is_auth_page(&url(&format!("https://x.com{path}"))),
                "{path}"
            );
        }
        assert!(!is_auth_page(&url("https://example.com/login")));
    }

    #[test]
    fn first_launch_starts_on_the_system_colour_then_on_the_saved_one() {
        assert_eq!(launch_background(None, false), Color(255, 255, 255, 255));
        assert_eq!(launch_background(None, true), Color(0, 0, 0, 255));
        assert_eq!(
            launch_background(Some([21, 32, 43]), false),
            Color(21, 32, 43, 255)
        );
    }

    #[test]
    fn page_colours_map_to_the_three_x_themes() {
        assert_eq!(theme_name([0, 0, 0]), "black");
        assert_eq!(theme_name([21, 32, 43]), "dim");
        assert_eq!(theme_name([255, 255, 255]), "light");
    }

    #[test]
    fn window_never_exceeds_a_small_work_area() {
        // 1920x1080 at 175 percent, with a 48px taskbar.
        let frame =
            compute_centered_work_area_frame((0, 0), (1920, 1032), (0, 0), 1.75, (1300.0, 850.0));
        assert!(frame.width * 1.75 <= 1920.0 && frame.height * 1.75 <= 1032.0);
        assert!(frame.x >= 0 && frame.y >= 0);
        // Plenty of room: the default size, centred.
        let frame =
            compute_centered_work_area_frame((100, 0), (2560, 1400), (0, 0), 1.0, (1300.0, 850.0));
        assert_eq!(
            frame,
            WorkAreaFrame {
                width: 1300.0,
                height: 850.0,
                x: 730,
                y: 275
            }
        );
    }

    #[test]
    fn window_controls_accept_only_known_actions() {
        for action in [
            "minimize",
            "toggle_maximize",
            "is_maximized",
            "close",
            "drag",
        ] {
            assert!(WindowAction::parse(action).is_some(), "{action}");
        }
        assert!(WindowAction::parse("destroy").is_none());
    }

    #[test]
    fn only_a_completed_sign_in_closes_popups() {
        assert_eq!(
            on_session_report(Session::Unknown, true),
            (Session::In, false)
        );
        assert_eq!(on_session_report(Session::In, true), (Session::In, false));
        assert_eq!(on_session_report(Session::Out, true), (Session::In, true));
        assert_eq!(on_session_report(Session::In, false), (Session::Out, false));
    }

    fn args<'a>(list: &'a [&'a str]) -> Vec<&'a str> {
        list.to_vec()
    }

    // ── sniff_image_extension ────────────────────────────────────────

    #[test]
    fn sniff_image_extension_follows_magic_bytes() {
        assert_eq!(
            sniff_image_extension(&[0x89, b'P', b'N', b'G', 0, 0]),
            "png"
        );
        assert_eq!(sniff_image_extension(b"RIFF\0\0\0\0WEBPVP8 "), "webp");
        assert_eq!(sniff_image_extension(b"GIF89a"), "gif");
        assert_eq!(sniff_image_extension(b"\0\0\0\x1cftypavif"), "avif");
        assert_eq!(sniff_image_extension(b"\0\0\0\x1cftypheic"), "heic");
        assert_eq!(sniff_image_extension(b"BM\0\0\0\0"), "bmp");
        assert_eq!(sniff_image_extension(&[0xFF, 0xD8, 0xFF, 0xE0]), "jpg");
        // Short or unreadable heads fall back to the old default.
        assert_eq!(sniff_image_extension(b"RIFF"), "jpg");
        assert_eq!(sniff_image_extension(&[]), "jpg");
    }

    // ── compose_webview_browser_args ─────────────────────────────────

    #[test]
    fn default_args_allow_unmuted_autoplay() {
        assert!(DEFAULT_WEBVIEW_BROWSER_ARGS.contains("--autoplay-policy=no-user-gesture-required"));
    }

    #[test]
    fn compose_keeps_stock_when_no_override() {
        assert_eq!(
            compose_webview_browser_args(DEFAULT_WEBVIEW_BROWSER_ARGS, None),
            DEFAULT_WEBVIEW_BROWSER_ARGS
        );
    }

    #[test]
    fn compose_ignores_empty_override() {
        assert_eq!(
            compose_webview_browser_args(DEFAULT_WEBVIEW_BROWSER_ARGS, Some("   ")),
            DEFAULT_WEBVIEW_BROWSER_ARGS
        );
    }

    #[test]
    fn compose_reinjects_wry_defaults() {
        let composed = compose_webview_browser_args(
            DEFAULT_WEBVIEW_BROWSER_ARGS,
            Some("--disable-gpu-compositing"),
        );
        assert!(composed.starts_with(WRY_DEFAULT_BROWSER_ARGS));
        assert!(composed.contains("--disable-gpu-compositing"));
    }

    #[test]
    fn compose_does_not_duplicate_wry_defaults() {
        let composed = compose_webview_browser_args(
            DEFAULT_WEBVIEW_BROWSER_ARGS,
            Some("--disable-features=msWebOOUI,Foo"),
        );
        assert_eq!(composed.matches("msWebOOUI").count(), 1);
    }

    // ── remove_disabled_feature ──────────────────────────────────────

    #[test]
    fn remove_feature_drops_only_the_named_flag() {
        let result = remove_disabled_feature(
            "--disable-features=msWebOOUI,CalculateNativeWinOcclusion,msPdfOOUI",
            "CalculateNativeWinOcclusion",
        );
        assert_eq!(result, "--disable-features=msWebOOUI,msPdfOOUI");
    }

    #[test]
    fn remove_feature_keeps_other_tokens() {
        // The named feature is the ONLY list entry: the empty --disable-features
        // token is dropped entirely, other switches survive untouched.
        let result = remove_disabled_feature(
            "--disable-features=CalculateNativeWinOcclusion --disable-gpu-compositing",
            "CalculateNativeWinOcclusion",
        );
        assert_eq!(result, "--disable-gpu-compositing");
    }

    #[test]
    fn remove_feature_removes_empty_list_token() {
        let result = remove_disabled_feature(
            "--disable-features=CalculateNativeWinOcclusion",
            "CalculateNativeWinOcclusion",
        );
        assert_eq!(result, "");
    }

    // ── remove_browser_switch ────────────────────────────────────────

    #[test]
    fn remove_switch_drops_only_the_named_switch() {
        let result = remove_browser_switch(
            "--disable-features=A,B --disable-direct-composition-video-overlays --other",
            "--disable-direct-composition-video-overlays",
        );
        assert_eq!(result, "--disable-features=A,B --other");
    }

    #[test]
    fn remove_switch_tolerates_absent_switch() {
        let result = remove_browser_switch(
            "--disable-features=A",
            "--disable-direct-composition-video-overlays",
        );
        assert_eq!(result, "--disable-features=A");
    }

    // ── resolve_launch_config ────────────────────────────────────────

    #[test]
    fn default_config_is_stock() {
        let config = resolve_launch_config(args(&[]));
        assert_eq!(config, LaunchConfig::stock());
        assert!(config.webview_args.contains(GPU_OCCLUSION_FIX_FEATURE));
        assert!(config.webview_args.contains(GPU_VIDEO_OVERLAY_SWITCH));
        assert!(config.dark_background);
        assert!(!config.webview_diagnostics);
    }

    #[test]
    fn webview_default_drops_fix_and_dark_background() {
        let config = resolve_launch_config(args(&["--webview-default"]));
        assert!(!config.webview_args.contains(GPU_OCCLUSION_FIX_FEATURE));
        // Both rendering workarounds are dropped: the overlay switch too.
        assert!(!config.webview_args.contains(GPU_VIDEO_OVERLAY_SWITCH));
        assert!(!config.dark_background);
        // The wry defaults (mini-menu / SmartScreen suppression) survive.
        assert!(config.webview_args.contains("msWebOOUI"));
    }

    #[test]
    fn no_occlusion_fix_keeps_dark_background() {
        let config = resolve_launch_config(args(&["--no-occlusion-fix"]));
        assert!(!config.webview_args.contains(GPU_OCCLUSION_FIX_FEATURE));
        assert!(config.dark_background);
        assert!(config.webview_args.contains("msWebOOUI"));
    }

    #[test]
    fn no_gpu_video_overlays_fix_drops_only_the_overlay_switch() {
        let config = resolve_launch_config(args(&["--no-gpu-video-overlays-fix"]));
        assert!(!config.webview_args.contains(GPU_VIDEO_OVERLAY_SWITCH));
        // The occlusion fix and the dark background stay.
        assert!(config.webview_args.contains(GPU_OCCLUSION_FIX_FEATURE));
        assert!(config.dark_background);
        assert!(config.webview_args.contains("msWebOOUI"));
    }

    #[test]
    fn webview_args_override_wins_and_keeps_wry_defaults() {
        let config = resolve_launch_config(args(&["--webview-args", "--disable-gpu-compositing"]));
        assert!(config.webview_args.starts_with(WRY_DEFAULT_BROWSER_ARGS));
        assert!(config.webview_args.contains("--disable-gpu-compositing"));
        // A full override does NOT silently re-add the occlusion fix.
        assert!(!config.webview_args.contains(GPU_OCCLUSION_FIX_FEATURE));
        assert!(config.dark_background);
    }

    #[test]
    fn webview_args_equals_form_works() {
        let config = resolve_launch_config(args(&["--webview-args=--disable-gpu"]));
        assert!(config.webview_args.contains("--disable-gpu"));
    }

    #[test]
    fn diagnostics_flag_enables_mode() {
        let config = resolve_launch_config(args(&["--webview-diagnostics"]));
        assert!(config.webview_diagnostics);
        // Diagnostics alone does not change the workarounds.
        assert_eq!(config.webview_args, DEFAULT_WEBVIEW_BROWSER_ARGS);
    }

    #[test]
    fn flags_combine() {
        let config = resolve_launch_config(args(&[
            "--webview-diagnostics",
            "--no-occlusion-fix",
            "--webview-args=--disable-gpu-compositing",
        ]));
        assert!(config.webview_diagnostics);
        assert!(!config.webview_args.contains(GPU_OCCLUSION_FIX_FEATURE));
        assert!(config.webview_args.contains("--disable-gpu-compositing"));
        assert!(config.webview_args.contains("msWebOOUI"));
    }

    #[test]
    fn unrelated_flags_are_ignored() {
        let config = resolve_launch_config(args(&["--minimized", "--webview-diagnostics"]));
        assert!(config.webview_diagnostics);
        assert_eq!(config.webview_args, DEFAULT_WEBVIEW_BROWSER_ARGS);
    }

    // ── parse_css_color_to_native (theme background sync) ────────────

    #[test]
    fn css_rgb_parses() {
        assert_eq!(
            parse_css_color_to_native("rgb(255, 255, 255)"),
            Some(Color(255, 255, 255, 255))
        );
        assert_eq!(
            parse_css_color_to_native("rgb(21, 32, 43)"),
            Some(Color(21, 32, 43, 255))
        );
    }

    #[test]
    fn css_hex_parses() {
        assert_eq!(
            parse_css_color_to_native("#0f1419"),
            Some(Color(15, 20, 25, 255))
        );
        assert_eq!(
            parse_css_color_to_native("#fff"),
            Some(Color(255, 255, 255, 255))
        );
    }

    #[test]
    fn css_transparent_and_garbage_return_none() {
        assert_eq!(parse_css_color_to_native("transparent"), None);
        assert_eq!(parse_css_color_to_native(""), None);
        assert_eq!(parse_css_color_to_native("rgb(1, 2)"), None);
    }

    #[test]
    fn bare_rgb_component_list_parses() {
        // The exact XNOWBG: title-ping payload form.
        assert_eq!(
            parse_css_color_to_native("255,255,255"),
            Some(Color(255, 255, 255, 255))
        );
        assert_eq!(
            parse_css_color_to_native("15,20,25"),
            Some(Color(15, 20, 25, 255))
        );
        assert_eq!(parse_css_color_to_native("1,2,3,4"), None);
    }

    #[test]
    fn sanitize_path_segment_prefixes_windows_reserved_names() {
        assert_eq!(sanitize_path_segment("CON"), "_CON");
        assert_eq!(sanitize_path_segment("nul.txt"), "_nul.txt");
        assert_eq!(sanitize_path_segment("COM1"), "_COM1");
        assert_eq!(sanitize_path_segment("../evil"), "evil");
    }

    #[test]
    fn navigation_allows_internal_schemes_and_embedded_auth_frames() {
        assert!(is_allowed_in_page_navigation(&url("about:blank")));
        assert!(is_allowed_in_page_navigation(&url("https://x.com/home")));
        assert!(is_allowed_in_page_navigation(&url(
            "https://accounts.google.com/gsi/button?theme=outline"
        )));
        assert!(!is_allowed_in_page_navigation(&url(
            "https://accounts.google.com/o/oauth2/v2/auth"
        )));
        assert!(!is_allowed_in_page_navigation(&url(
            "https://example.com/article"
        )));
    }
}
