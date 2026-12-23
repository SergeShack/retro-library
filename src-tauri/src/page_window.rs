//! The connected console's own page (Over The Hare, or Down To The Wire over USB) in a window of the
//! app. The window gets the session the app has, so the page does not ask for the PIN.
//! The page is a guest here: no capability names this window, so it cannot call the app's commands.

use crate::hare::Session;
use std::sync::Mutex;
use tauri::webview::{Cookie, NewWindowResponse};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;

pub const LABEL: &str = "console-page";

/// The address and session the window was last opened with.
static SHOWN: Mutex<Option<(String, String)>> = Mutex::new(None);

/// The session as the page's cookie. Cookies do not depend on the port.
fn cookie(url: &Url, token: &str) -> Option<Cookie<'static>> {
    Some(Cookie::build(("hare", token.to_string())).domain(url.host_str()?.to_string()).path("/").http_only(true).build())
}

/// Not for a synchronous command: on Windows making a window in one hangs.
pub fn open(app: &AppHandle, s: &Session, name: &str) -> Result<(), String> {
    let err = |e: tauri::Error| e.to_string();
    let url = Url::parse(&s.base).map_err(|e| e.to_string())?;
    let mut shown = SHOWN.lock().unwrap();
    let now = (s.base.clone(), s.token().to_string());
    let win = app.get_webview_window(LABEL);
    if win.is_none() || shown.as_ref() != Some(&now) {
        // All windows share their cookies, so it is there before the page loads.
        let main = app.get_webview_window("main").ok_or("no window")?;
        main.set_cookie(cookie(&url, s.token()).ok_or("The console's address has no host")?).map_err(err)?;
    }
    let title = format!("{name} - {}", s.base.trim_start_matches("http://"));
    if let Some(win) = win {
        // The same session: leave the page alone, it may be uploading.
        if shown.as_ref() != Some(&now) {
            win.set_title(&title).map_err(err)?;
            win.navigate(url).map_err(err)?;
        }
        win.unminimize().map_err(err)?;
        win.set_focus().map_err(err)?;
    } else {
        let opener = app.clone();
        let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(url));
        // Unlike Windows, a Mac downloads nothing unless told to. They go to Downloads.
        #[cfg(target_os = "macos")]
        let window = window.on_download(|_, _| true);
        window
            .title(title)
            .inner_size(1040.0, 760.0)
            // Otherwise files cannot be dropped on the page on Windows.
            .disable_drag_drop_handler()
            // Links to other sites belong in the browser.
            .on_new_window(move |url, _| {
                if matches!(url.scheme(), "http" | "https") {
                    let _ = opener.opener().open_url(url.as_str(), None::<&str>);
                }
                NewWindowResponse::Deny
            })
            .build()
            .map_err(err)?;
    }
    *shown = Some(now);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_is_for_the_console_only() {
        let c = cookie(&Url::parse("http://192.168.1.9:8080").unwrap(), "t0ken").unwrap();
        assert_eq!((c.name(), c.value(), c.domain(), c.path()), ("hare", "t0ken", Some("192.168.1.9"), Some("/")));
    }
}
