# 🔒 Security & Privacy Policy

The security, privacy, and integrity of **X-Now** and its users are top priorities.

---

## 🛡️ Supported Versions

| Version | Supported | Security Maintenance |
| :--- | :---: | :--- |
| **`2.7.x`** | ✅ | Active security support and bug fixes (current release line) |
| `2.6.x` | ⚠️ | Previous release line; update to v2.7.x when possible |
| `2.5.x` | ⚠️ | Previous release line; update to v2.7.x when possible |
| `2.1.x` | ⚠️ | Previous release line; update to v2.7.x when possible |
| `2.0.x` | ⚠️ | Older release line; update to v2.7.x when possible |
| `1.0.x` – `1.1.x` | ⚠️ | Legacy — maintained only for critical security issues |
| `< 1.0.0` | ❌ | Pre-release / superseded versions |

---

## 🔐 Core Security & Privacy Guarantees

- **No analytics, no tracking, no remote database.** X-Now does not collect, transmit, or store any of your X activity. There is no telemetry, no ad SDK, and no account database.
- **Your session stays local.** The signed-in session lives in WebView2's on-disk profile on *your* computer. X-Now has no profile manager and never sees your password — you sign in through X's own official page inside the app.
- **Minimal native bridge.** The app exposes only a handful of narrow capabilities: opening safe external HTTP(S) URLs in the default browser, preparing the download folder, saving media bytes, downloading a media URL that X itself has already exposed, reading and changing X-Now's settings (validated values only), and opening the folder of a file X-Now saved. Every command validates its input.
- **Local settings only.** `settings.json` in `%APPDATA%\com.xnow.desktop` holds preferences and the paths of the last 50 saved files. It is never uploaded.
- **External links are routed safely.** Only `http`/`https` URLs (with no CR/LF injection) are ever opened externally; everything else stays in-app or is denied.
## Capabilities & the remote page

X-Now is a Tauri v2 app whose only page is the official x.com website. Tauri's access-control list (ACL) is therefore configured with least privilege:

- **Local origins** (bundled UI shells): event listening and scoped commands on the dedicated `downloader` window only (`src-tauri/capabilities/downloader.json`: `open_downloader_window`, `take_pending_downloader_context`, `inspect_x_post`, `download_post_selection`, `save_post_text`, `open_downloads_folder`, `open_external_url`, `prepare_download_folder`, `get_settings`, `window_control`).
- **Remote origin** (`https://x.com/*`, capability `remote-x-com` in `src-tauri/capabilities/remote.json`): **ten** narrow commands: `download_media`, `save_media_bytes`, `open_external_url`, `prepare_download_folder`, `get_settings`, `update_settings` (validated patches only; launch-at-login cannot be set from the page), `open_saved_folder` (only folders X-Now saved), `open_downloader_window`, `save_post_media` (one post's media, into the download folder), and `window_control` (minimize, maximize, move or close the calling window). The x.com page cannot reach the shell, the filesystem, or any other command.
- **Reading a pasted link:** the post opens in a hidden window, where nothing can play, that shares your X session, for at most 15 seconds. Its answer is read as data and it has no native commands.

Media saving is opt-in and local. Downloads go only to `Downloads\X-Now` (or your OS's equivalent download folder). Nothing is uploaded anywhere.
- **Media is fetched as the page exposes it.** X-Now downloads X's CDN URLs (`pbs.twimg.com`, `video.twimg.com`) with a standard browser user-agent and the post URL as referer; it does not bypass X access controls.
- **Video resolution is post-scoped only.** A video is resolved exclusively from the clicked post (its own URL, its post page, or resources pinned to it via the poster's media ID) — page-wide shortcuts are never taken, X's own UI assets (`pbs.twimg.com/static/*`) are excluded from every candidate path, and HLS playlists are never saved as files.
- **Video hand-off is a browser redirect.** When X exposes only a streamed `blob:` URL, the video path opens the external [Cobalt](https://cobalt.tools/) service in your default browser; X-Now does not store the copied post link.

## 🧪 Security-Conscious Development

- Rust + Tauri v2 with a minimal dependency set; the only Windows-specific dependency is target-gated and used for the audio-session mute, page sleep and blocking app-launch links.
- Repository checks cover Rust formatting and unit tests, the JavaScript contract and UI harnesses (`npm run test:all`), and the live Settings suite (`npm run test:live`, Windows).
- Windows and Linux packages are built on the maintainer's PC and the macOS package on GitHub Actions, all from the same commit. They are published through GitHub Releases with one `SHA256SUMS.txt`.

## Release authenticity

The current v2.7.0 release packages are unsigned. Windows SmartScreen and macOS Gatekeeper can show warnings for that reason. Download packages from the project's official GitHub Release, compare their hashes with `SHA256SUMS.txt`, and install only files whose hashes match. Code signing and notarization will be added when release certificates are configured.

## 📋 What to Treat as Private

- WebView session data and your signed-in account state.
- Downloaded media in `Downloads\X-Now`.
- Any copied X post URL.

---

## 🐛 Reporting a Vulnerability

We take security reports seriously. To report a vulnerability:

1. **Do not** open a public issue with exploit details or account data.
2. Email the maintainer privately via the GitHub profile: [@benedictusrey](https://github.com/benedictusrey) — or open a GitHub issue *without* sensitive details and ask for a secure channel.
3. Include: affected version, platform, a minimal description of the issue, and steps to reproduce (no credentials, no session data, no private media).

You will receive an acknowledgement within a few days and a status update as the issue is investigated. Public disclosure happens only after a fix ships.

---

*Authored and maintained with ❤️ by [@benedictusrey](https://github.com/benedictusrey)*
