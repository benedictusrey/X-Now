# X-Now v2.7.0

A window without a title bar, a new Downloader that reads any post you can see, new Settings and About, and a calmer start and sign-in.

## Download

Choose the file for your system from the [v2.7.0 release assets](https://github.com/benedictusrey/X-Now/releases/tag/v2.7.0). Every file is listed with its SHA-256 hash in [`SHA256SUMS.txt`](https://github.com/benedictusrey/X-Now/releases/download/v2.7.0/SHA256SUMS.txt).

| System | File | How to install |
|---|---|---|
| **Windows 10/11, 64-bit** | [X-Now_2.7.0_windows_x64-setup.exe](https://github.com/benedictusrey/X-Now/releases/download/v2.7.0/X-Now_2.7.0_windows_x64-setup.exe) **(recommended)** | Run the file and follow the installer |
| Windows, managed install | [X-Now_2.7.0_windows_x64_en-US.msi](https://github.com/benedictusrey/X-Now/releases/download/v2.7.0/X-Now_2.7.0_windows_x64_en-US.msi) | Windows Installer package |
| Windows, no install | [X-Now_2.7.0_windows_x64-portable.exe](https://github.com/benedictusrey/X-Now/releases/download/v2.7.0/X-Now_2.7.0_windows_x64-portable.exe) | Run it directly |
| **macOS 11 or newer** (Apple Silicon and Intel) | [X-Now_2.7.0_universal.dmg](https://github.com/benedictusrey/X-Now/releases/download/v2.7.0/X-Now_2.7.0_universal.dmg) | Open the DMG and drag X-Now to Applications |
| **Linux, most distributions** | [X-Now_2.7.0_amd64.AppImage](https://github.com/benedictusrey/X-Now/releases/download/v2.7.0/X-Now_2.7.0_amd64.AppImage) | Run `chmod +x` on the file, then run it |
| Debian, Ubuntu | [X-Now_2.7.0_amd64.deb](https://github.com/benedictusrey/X-Now/releases/download/v2.7.0/X-Now_2.7.0_amd64.deb) | `sudo apt install ./X-Now_2.7.0_amd64.deb` |
| Fedora, RHEL, openSUSE | [X-Now_2.7.0_x86_64.rpm](https://github.com/benedictusrey/X-Now/releases/download/v2.7.0/X-Now_2.7.0_x86_64.rpm) | Open it with your package installer |

**Requirements:** Windows needs the Microsoft Edge WebView2 Runtime, which Windows 11 includes. macOS needs nothing more. On Linux, the AppImage brings its own web engine, and the `.deb` and `.rpm` install WebKitGTK 4.1 through your package manager. Audio extraction (`.m4a`), HLS stream remuxing, and GIF conversion use `ffmpeg` when installed on `PATH`.

### Verify your download

- **Windows (PowerShell):** `Get-FileHash .\X-Now_2.7.0_windows_x64-setup.exe -Algorithm SHA256`, then compare the hash with its line in `SHA256SUMS.txt`.
- **Linux:** `grep "X-Now_2.7.0_amd64.AppImage" SHA256SUMS.txt | sha256sum -c -` (use your file's name).
- **macOS:** `grep "X-Now_2.7.0_universal.dmg" SHA256SUMS.txt | shasum -a 256 -c -`.

## What's new

- **X-Now title bar:** X fills the whole window. Minimize, Maximize and Close sit in the top right corner, the empty top edge moves the window, and a double click on it maximizes. Settings can bring the system title bar back. If a page cannot draw the buttons, for example without a network, the system title bar returns by itself.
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

## Known limits

- Packages are unsigned. Windows SmartScreen and macOS Gatekeeper may show a warning. On macOS, right-click X-Now and choose **Open** the first time.
- Audio extraction (`.m4a`), `.m3u8` HLS remuxing, and `.mp4`→`.gif` conversion require `ffmpeg` on `PATH`.
- No Windows ARM64 build.

### Linux

- **Wayland:** X-Now draws without GPU compositing there to avoid black video, so scrolling and video are slower than on Windows and macOS. `WEBKIT_DISABLE_COMPOSITING_MODE=0` turns that off on drivers that do not need it.
- **Google and Apple sign-in windows** are blocked on Linux because WebKitGTK leaves them blank. Sign in with your email, username or phone.

## More

- [Changelog](https://github.com/benedictusrey/X-Now/blob/main/CHANGELOG.md)
