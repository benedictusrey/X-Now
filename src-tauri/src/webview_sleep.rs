//! WebView2 calls that wry does not expose (Windows only): sleep for the hidden
//! X window, and a block on links that launch other apps.
//!
//! When the window is minimized or hidden, the page is put into WebView2's
//! suspended state and the memory target is lowered, which releases most of the
//! renderer memory. Restoring resumes the page and returns the target to normal.
//! Every call is best effort: a failure leaves the page running, as before.

use tauri::webview::PlatformWebview;
use webview2_com::{
    take_pwstr, LaunchingExternalUriSchemeEventHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_18, ICoreWebView2_19, ICoreWebView2_3,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    },
    TrySuspendCompletedHandler,
};
use windows::core::{Interface, PWSTR};

/// Mail and phone links may leave the app. Everything else is X's page trying to
/// open its native app, which makes Windows offer to install one.
fn may_launch(uri: &str) -> bool {
    let scheme = uri.split(':').next().unwrap_or("").to_ascii_lowercase();
    matches!(scheme.as_str(), "mailto" | "tel")
}

/// Stops the page from launching the native X app or its store page.
pub fn block_app_links(webview: &PlatformWebview) {
    let handler = LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            unsafe {
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                if !may_launch(&uri) {
                    args.SetCancel(true)?;
                    eprintln!("[X-Now] Blocked a link that opens another app: {uri}");
                }
            }
        }
        Ok(())
    }));
    unsafe {
        // Older Edge runtimes lack this interface; the link then behaves as before.
        let Ok(core) = webview
            .controller()
            .CoreWebView2()
            .and_then(|core| core.cast::<ICoreWebView2_18>())
        else {
            return;
        };
        let mut token = 0;
        let _ = core.add_LaunchingExternalUriScheme(&handler, &mut token);
    }
}

/// Sleep (`true`) or wake (`false`) the page behind this webview.
pub fn set_sleeping(webview: &PlatformWebview, sleeping: bool) {
    unsafe {
        let controller = webview.controller();
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };
        // Edge refuses to suspend a webview that still counts as visible.
        let _ = controller.SetIsVisible(!sleeping);
        if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
            if sleeping {
                // Completion is asynchronous; the log line shows whether Edge
                // actually suspended the page (it can refuse while visible).
                let handler = TrySuspendCompletedHandler::create(Box::new(|error, suspended| {
                    eprintln!("[X-Now] Page suspend: hr={error:?} suspended={suspended:?}");
                    Ok(())
                }));
                let _ = core3.TrySuspend(&handler);
            } else {
                let _ = core3.Resume();
            }
        }
        if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
            let level = if sleeping {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            let _ = core19.SetMemoryUsageTargetLevel(level);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::may_launch;

    #[test]
    fn only_mail_and_phone_links_leave_the_app() {
        assert!(may_launch("mailto:a@example.com") && may_launch("TEL:+1555"));
        for uri in [
            "twitter://post?id=20",
            "x://home",
            "ms-windows-store://pdp",
            "intent:x",
            "",
        ] {
            assert!(!may_launch(uri), "{uri}");
        }
    }
}
