# Release Notes: X-Now v2.7.0

A window without a title bar, a new Downloader that reads any post you can see, new Settings and About, and a calmer start and sign-in.

**Download:** [v2.7.0 release page](https://github.com/benedictusrey/X-Now/releases/tag/v2.7.0). File verification instructions are in [docs/releases/X-Now_v2.7.0.md](docs/releases/X-Now_v2.7.0.md).

## What's new

- **X-Now title bar:** X fills the whole window. Minimize, Maximize and Close sit in the top right corner, the empty top edge moves the window, and a double click on it maximizes. Settings can bring the Windows title bar back. If a page cannot draw the buttons, for example without a network, the system title bar returns by itself.
- **New X-Now Downloader:** one link field, a large preview with a filmstrip, and every quality in view with its dimensions and approximate size. Downloads show real progress, and a failure says why and offers *Try again*.
- **Any post you can see:** the Downloader reads the post through X's own page, with your session. Links work in every common form, also inside other text, without `https://`, or as a bare number. Quoted posts, 4K video and posts without media are handled.
- **New Settings and About:** one centred window with seven sections, live values in the list, and a 24-hour ruler for Quiet hours.
- **Calmer start and sign-in:** the window opens in your last theme's colour once X has drawn, X-Now's buttons stay off the login page, and X's "Get the app" prompts and app-launch links are blocked.

## Fixed

- Pasted links failed for every kind of post, because the public addresses X-Now used no longer answer.
- After a failed or cleared inspection, the previous post could still be downloaded by mistake.
- Long videos were stopped after 5 minutes and replaced by a lower quality without a word. A download now stops only when it stalls, and the Downloader says so when it saves another quality.
- "Original PNG" of a JPG photo does not exist on X. The list now offers only files that do.
- The file name preview could show today's date instead of the post's.
- The feed buttons were pinned over X's login, error and photo pages, and jumped when the sidebar appeared.
- The sign-in window could close too early, reload the page during sign-in, or open on another monitor.
- Tray check marks showed factory defaults after every launch, and a tray click could not hide the window.
- With *Hide to tray on close* off, closing X-Now did not quit while the Downloader was open.
- Starting at sign-in never paused or slept the hidden page.
- A damaged `settings.json` was reset without a trace.
- Restoring the window undid a mute set in the Windows Volume Mixer.

---

# Release Notes: X-Now v2.6.0

Native **X-Now Downloader** (accessible from the top-left rail to the left of **Refresh feed**, right-click context menu, tray **Tools**, and `Ctrl/Cmd+Shift+D`), multi-platform stability fixes, and memory/CPU optimizations across Windows, Linux, and macOS.

**Download:** [v2.6.0 release page](https://github.com/benedictusrey/X-Now/releases/tag/v2.6.0). File verification instructions are in [docs/releases/X-Now_v2.6.0.md](docs/releases/X-Now_v2.6.0.md).

## What's new

- **X-Now Downloader:** save single photos, HD MP4/HLS videos, animated GIFs, `.m4a` audio tracks (via FFmpeg), editable post text (`.txt`), or complete post bundles (`post.txt` + `metadata.json` + media) from X/Twitter URLs or active feed posts (`Ctrl/Cmd+Shift+D`).
- **Built-in Image Zoom Slider & Shortcuts:** `Ctrl/Cmd+click` (or right-click → *View / Zoom image*) opens a `10%–400%` zoom viewer with drag-to-pan, mouse-wheel zoom, and keyboard shortcuts (`+`/`−`, `0`/`F` fit, `1` actual size, arrows pan, `Esc` close); Downloader image previews include a `100%–400%` zoom bar as well.
- **High-compatibility downloads:** prefers universal `JPG` over `WebP` (while keeping `PNG` lossless when native), fixes HLS `.m3u8` → `.mp4` audio playback (`aac_adtstoasc`), produces compact looped GIFs, and guards Windows reserved filenames safely across platforms.
- **Top-left rail Downloader icon:** sits directly left of **Refresh feed** with adaptive sizing on compact sidebars and `Dim` / `Black` / `Light` theme support.
- **Performance & memory optimizations:** single filtered DOM observer, eliminated per-scroll regex/array churn, suspended hidden timers/theme probes, linear `O(N)` audio process-tree discovery, reduced watchdog wakeups, and gated startup diagnostics behind `--webview-diagnostics`.

## Fixed

- Wayland minimize/hide detection bug, Linux WebKitGTK Wayland/DMA-BUF video freeze & compositing clipping guards, broken Linux OAuth popup loop (plus already-signed-in popup suppression across platforms), internal/embedded OAuth frame navigation, AppImage GStreamer `bundleMediaFramework`, Windows `CreateToolhelp32Snapshot` handle leak, cross-filesystem FFmpeg temp rename fix, `pbs.twimg.com` `.jpg`/`.png` suffix normalization, silent GIF audio guard, WCAG AA contrast & touch/keyboard zoom polish, WebView2 `TrySuspend()` pause-before-suspend race, settings write lock fallback on Windows, serialized async settings saves, and diagnostic prefixes leaking into the window titlebar.

---

# Release Notes: X-Now v2.5.0

Settings panel, Quiet hours, unmuted videos while X-Now is active, and fixes for sign-in, video sound on Windows, the Task Manager icon and scroll flashes.

**Download:** [v2.5.0 release page](https://github.com/benedictusrey/X-Now/releases/tag/v2.5.0). The file list and verification steps are in [docs/releases/X-Now_v2.5.0.md](docs/releases/X-Now_v2.5.0.md). The full technical record is in [docs/releases/X-Now_v2.5.0-record.md](docs/releases/X-Now_v2.5.0-record.md).

## What's new

- **Settings:** open from the X-Now button beside X's logo or from the tray. Covers the window, minimize, media, Quiet hours, zoom, theme, motion and saved media.
- **Unmute videos when X-Now is active:** on by default. Turn it off in Settings to keep X's muted default.
- **Quiet hours:** pause and mute video on a schedule.
- **Refresh** beside the logo: loads new posts in place.

## Fixed

- Google and Apple sign-in windows close by themselves after sign-in.
- Video sound on Windows in the foreground.
- Blank Task Manager icon.
- Black flashes while scrolling.

Packages are unsigned. Windows SmartScreen and macOS Gatekeeper may warn.

---

# Release Notes: X-Now v2.1.0

<p align="center">
  <img src="icons/icon.png" width="96" height="96" alt="X-Now icon"><br>
  <strong>X-Now v2.1.0</strong><br>
  <em>Readable typography, a structured native tray, and a consistent desktop identity.</em>
</p>

X-Now v2.1.0 refines the native desktop layer around the official X website. The release keeps the v2.0.0 tray, media, audio, login, and external-link features while improving the parts you see and use every day.

## What's new

### Rendering stability: no more bleached windows, black flash bands, or scroll flashing

v2.1.0 also ships a set of WebView2 rendering fixes (documented in depth in `docs/BUILD_AND_FIXES.md`):

- The Chromium occlusion tracker is disabled for the app's webview, so video-heavy feeds can no longer leave the restored window bleached.
- DirectComposition video overlay planes are disabled, eliminating one-frame black bands around videos while scrolling or after restore/resize.
- The native background is now **theme-adaptive**: the page reports X's real theme color (`XNOWBG` protocol) and the app re-syncs the WebView2 background at runtime, so unpainted scroll/restore frames fill with the same color as the content instead of flashing as a contrasting band.
- A **video mount guard** eliminates the last "shocking" flash class: X's player chrome paints black for the first few frames at every static↔video post transition (before poster or first video frame is ready); the app now hides the fresh player until its first frame decodes, verified frame-by-frame with a CDP screencast harness. This includes recycled-player src swaps, which X's virtualized feed performs constantly while scrolling.
- The playback watchdog is event-driven (window events wake it instantly, 5 s fallback poll), fixing a restore-time pause race and cutting idle battery/CPU cost (~6× fewer OS wakeups while hidden in the tray).
- Every launch logs its effective WebView2 configuration, and per-launch toggles (`--no-occlusion-fix`, `--no-gpu-video-overlays-fix`, `--webview-default`, `--webview-args`, `--webview-diagnostics`) allow clean bisecting of any rendering regression.

### Readable typography inside X

- The post composer and reply boxes use **15px** text.
- The primary sidebar, the **More** button, its flyout, and X menu labels use **17px** text.
- The styles apply inside X-Now's window and do not change your X account settings.
- Unread-count badges keep their smaller size, so the larger navigation labels do not overwhelm status indicators.

### A clearer native tray menu

The tray menu now groups related actions into native submenus:

- **Navigate**: Home feed, Explore, Notifications, Messages, Bookmarks, and My profile.
- **Window**: Always on top, Launch on Startup, and Refresh.
- **View**: Zoom controls and Developer tools.
- **Tools**: Copy the current URL, open the current page in the default browser, compact memory and cache, and open the Cobalt downloader guide.
- **How to X-Now**: short usage reminders for media saving, links, the Escape key, and native playback controls.

The menu also provides **Show / Hide X-Now**, **About X-Now**, and **Quit X-Now**. Every actionable item has a purpose-made 16x16 icon. **Always on top** and **Launch on Startup** use native checkmarks that follow their current state.

### Consistent X-Now branding

The refreshed icon set in `icons/` now covers the application surfaces that users see:

- Window and taskbar identity.
- System tray identity with a purpose-made 32px render and a purpose-made 48px window render, keeping the brand sharp at common display scales.
- About card identity using the high-resolution `icon.png`.
- Application launcher and Windows executable identity.
- Windows NSIS installer and uninstaller identity through `icon.ico`.
- Native tray-menu glyphs for navigation and tools.

The repository includes the complete master icon kit (`icons/`) for reference and future packaging work.

### A more useful About card

**About X-Now** opens as an overlay inside the X window. It shows the X-Now icon, the current version, the Rust and Tauri foundation, the author credit, and a compact feature grid for:

- Media saving.
- Tray controls.
- Quiet minimize.
- External links in the default browser.

The overlay does not open a second application window and does not interrupt the signed-in page.

## What v2.1.0 includes from v2.0.0

X-Now v2.1.0 retains the desktop features introduced in v2.0.0:

- Close-to-tray behavior with instant media pause.
- Pause-on-minimize with page-side pausing, a Rust watchdog, and Windows audio-session mute protection.
- Smart tray Show / Hide behavior and optional hidden-to-tray startup.
- Full-resolution image saving and post-scoped video saving to `Downloads\X-Now`.
- Direct MP4 saving when X exposes a usable URL, with a Cobalt browser hand-off when X exposes only a streamed `blob:` URL.
- Bottom-right download status toasts and silent Windows downloads.
- External links opened by the operating system's default browser.
- In-app Google and Apple sign-in popups with automatic cleanup after login.
- A titlebar that shows the signed-in X handle.
- A persistent local WebView session with no X account database or analytics added by X-Now.

## Installer packages

The v2.1.0 GitHub Actions release pipeline builds native packages in parallel across Windows, macOS, and Linux:

| Platform | Package | Target and notes |
|---|---|---|
| Windows | `.exe` NSIS, `.msi` WiX, and `.exe` portable | x64; Windows 10/11; Edge WebView2 Runtime |
| macOS | One universal `.dmg` | arm64 plus x86_64; macOS 11 or newer |
| Linux | `.AppImage`, `.deb`, and `.rpm` | x64; WebKitGTK 4.1 runtime |

The pipeline validates the v2.1.0 version in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, and `src-tauri/Cargo.lock`. It checks the expected package types, verifies both macOS slices with `lipo`, and publishes verified SHA-256 manifests.

## Installation

### Windows

1. Install the [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) if Windows does not already provide it.
2. Run the downloaded NSIS `.exe` or WiX `.msi` installer.
3. Sign in through the official X page inside the app.
4. Use the tray icon for navigation, media saving, zoom, memory tools, and startup behavior.

### macOS

1. Open the universal `.dmg`.
2. Drag **X-Now** to Applications.
3. On first launch, right-click the app and choose **Open**. The current unsigned build can trigger a Gatekeeper warning.
4. Sign in through the X page inside the app.

### Linux

For the AppImage:

```bash
chmod +x *.AppImage
./*.AppImage
```

For `.deb` or `.rpm`, use your distribution's package installer. The runtime needs WebKitGTK 4.1. GNOME users may also need an AppIndicator extension for tray support.

## Important usage and trust notes

- X-Now is not affiliated with, sponsored by, or maintained by X Corp. or Twitter, Inc.
- X-Now handles X content inside WebView2 on Windows and WebKit on macOS and Linux.
- Media saving uses URLs that X exposes to the page. X-Now does not bypass X access controls.
- Downloaded media belongs to the post's author. Follow X's terms, local law, and the rights attached to the media.
- The current release packages are unsigned. Windows SmartScreen and macOS Gatekeeper may display trust warnings until code signing and notarization certificates are configured.
- Verify downloaded installers with the published `SHA256SUMS.txt` file before installing.

## Related documentation

- [README.md](README.md): product overview, feature guide, and user installation steps.
- [CHANGELOG.md](CHANGELOG.md): version-by-version technical history.
- [SECURITY.md](SECURITY.md): privacy model, Tauri capabilities, and vulnerability reporting.
- [docs/RELEASE_PIPELINE.md](docs/RELEASE_PIPELINE.md): GitHub Actions workflow guide, artifact verification, and release steps.

---

Authored and maintained by [@benedictusrey](https://github.com/benedictusrey).
