//! Embedded web browser: a borderless window owned by `main`, laid
//! over the central terminal pane so it reads as part of the app.
//!
//! A separate owned window instead of a second webview inside `main` keeps
//! `main` a single-webview window: Tauri's `get_webview_window("main")`
//! returns `None` once a window hosts several webviews, and the app relies on
//! it in many places. The frontend owns visibility and reports the pane
//! bounds; this module positions the window, tracks the page URL and title,
//! and serves the agent-facing mailbox actions (see `web_browser/mailbox.rs`).

use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;

use serde::Deserialize;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{
    AppHandle, Emitter, Manager, Runtime, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
#[cfg(not(target_os = "linux"))]
use tauri::{PhysicalPosition, PhysicalSize};

#[cfg(target_os = "linux")]
use gtk::prelude::{
    BinExt, Cast, ContainerExt, GtkWindowExt, ObjectExt, OverlayExt, OverlaySignals, WidgetExt,
};

use crate::commands::window::open_external_url;
use crate::commands::window::webview_data::InstanceDataDir;

use crate::web::automation_page::{board_address, AutomationPage};
use crate::web_server::{WebServerHandle, WebServerLifecycle};

mod mailbox;

#[cfg(test)]
pub(crate) use mailbox::is_web_browser_action;
pub(crate) use mailbox::{
    WEB_BROWSER_NAVIGATE_ACTION, WEB_BROWSER_RELOAD_ACTION, WEB_BROWSER_STATUS_ACTION,
};

pub use crate::phone::mailbox::browser::snapshot::WebBrowserSnapshot;

pub(crate) const WEB_BROWSER_WINDOW_LABEL: &str = "web-browser";
const MAIN_WINDOW_LABEL: &str = "main";
const DEFAULT_URL: &str = "about:blank";

/// Hosts of Tauri's own protocols. Add new registered schemes here and below.
const APP_PROTOCOL_HOSTS: [&str; 3] = ["tauri.localhost", "ipc.localhost", "asset.localhost"];

/// Emitted to the frontend whenever the URL, title, loading or visibility
/// changes.
const STATE_EVENT: &str = "web_browser_state";
/// Emitted when an agent navigates while the browser view is not shown, so
/// the frontend brings it up over the terminal pane.
const OPEN_REQUESTED_EVENT: &str = "web_browser_open_requested";

/// Pane rectangle in physical pixels, relative to the main window client
/// area. The frontend multiplies CSS pixels by `devicePixelRatio`, which
/// already folds in both the monitor scale and the webview zoom.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct PaneBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Default)]
struct BrowserModel {
    url: Option<String>,
    title: String,
    loading: bool,
    visible: bool,
    bounds: Option<PaneBounds>,
    main_listener: bool,
    /// Address of this app's question board while it is the committed page.
    board: Option<SocketAddr>,
}

impl BrowserModel {
    fn snapshot(&self) -> WebBrowserSnapshot {
        WebBrowserSnapshot {
            url: redact_remote_token(self.url.as_deref().unwrap_or(DEFAULT_URL)),
            title: self.title.clone(),
            loading: self.loading,
            visible: self.visible,
        }
    }
}

/// `url` without its `remoteToken` query pairs, so no snapshot (the agent-visible
/// `web-browser status` reply, the frontend state event) carries the web token. A URL that
/// does not parse or has no `remoteToken` pair is returned byte-identical.
pub(crate) fn redact_remote_token(url: &str) -> String {
    const TOKEN_KEY: &str = "remoteToken";
    let Ok(mut parsed) = Url::parse(url) else {
        return url.to_string();
    };
    if !parsed.query_pairs().any(|(key, _)| key == TOKEN_KEY) {
        return url.to_string();
    }
    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(key, _)| key != TOKEN_KEY)
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        parsed.query_pairs_mut().clear().extend_pairs(kept);
    }
    parsed.into()
}

/// Managed state, registered lazily by `state()`.
#[derive(Default)]
pub struct WebBrowserState(Mutex<BrowserModel>);

impl WebBrowserState {
    fn with<T>(&self, f: impl FnOnce(&mut BrowserModel) -> T) -> T {
        let mut model = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut model)
    }
}

/// Turns what a user or agent typed into a loadable URL. Accepts http, https,
/// file and about URLs, absolute file paths, and bare hosts (`example.com`,
/// `localhost:3000`). Anything else, `javascript:` included, is rejected.
pub(crate) fn normalize_url(input: &str) -> Result<Url, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("url is empty".to_string());
    }
    // Before `Url::parse`, which reads `C:\x` as scheme `c`.
    let path = std::path::Path::new(input);
    if path.is_absolute() {
        return Url::from_file_path(path).map_err(|()| format!("invalid file path: {input}"));
    }
    if let Ok(url) = Url::parse(input) {
        if matches!(url.scheme(), "http" | "https" | "file" | "about") {
            return Ok(url);
        }
    }
    if input.contains(char::is_whitespace) || input.contains("://") {
        return Err(format!("unsupported url: {input}"));
    }
    let host = input.split(['/', ':', '?', '#']).next().unwrap_or_default();
    let scheme = if host == "localhost" || host == "127.0.0.1" {
        "http"
    } else if host.contains('.') {
        "https"
    } else {
        return Err(format!("unsupported url: {input}"));
    };
    Url::parse(&format!("{scheme}://{input}")).map_err(|_| format!("unsupported url: {input}"))
}

/// Whether a page reaches this app's frontend or IPC endpoint without the ACL.
pub(crate) fn is_app_origin(url: &Url, dev_url: Option<&Url>) -> bool {
    if matches!(url.scheme(), "tauri" | "ipc" | "asset") {
        return true;
    }
    let host = url.host_str().unwrap_or_default().trim_end_matches('.');
    if matches!(url.scheme(), "http" | "https") && APP_PROTOCOL_HOSTS.contains(&host) {
        return true;
    }
    dev_url.is_some_and(|dev| dev.origin() == url.origin())
}

/// The dev server URL is an app origin in dev builds only.
fn dev_url<R: Runtime>(app: &AppHandle<R>) -> Option<Url> {
    tauri::is_dev()
        .then(|| app.config().build.dev_url.clone())
        .flatten()
}

/// Normalize a browser URL while refusing the app's own origins.
fn browser_url<R: Runtime>(app: &AppHandle<R>, input: &str) -> Result<Url, String> {
    let url = normalize_url(input)?;
    if is_app_origin(&url, dev_url(app).as_ref()) {
        return Err(format!("refused: {url} is the app's own origin"));
    }
    Ok(url)
}

/// Physical screen rectangle of the pane given the main client-area origin.
#[cfg(not(target_os = "linux"))]
pub(crate) fn screen_rect(origin: (i32, i32), bounds: PaneBounds) -> (i32, i32, u32, u32) {
    let x = origin.0 + bounds.x.round() as i32;
    let y = origin.1 + bounds.y.round() as i32;
    let width = bounds.width.round().max(1.0) as u32;
    let height = bounds.height.round().max(1.0) as u32;
    (x, y, width, height)
}

/// Keeps back/forward to one step per click; the page sees `history.go`.
pub(crate) fn history_script(delta: i32) -> String {
    format!("history.go({})", delta.clamp(-1, 1))
}

/// Registered on first use; `manage` is a no-op when another caller won.
fn state<R: Runtime>(app: &AppHandle<R>) -> tauri::State<'_, WebBrowserState> {
    if app.try_state::<WebBrowserState>().is_none() {
        app.manage(WebBrowserState::default());
    }
    app.state::<WebBrowserState>()
}

fn publish<R: Runtime>(app: &AppHandle<R>) -> WebBrowserSnapshot {
    let snapshot = state(app).with(|model| model.snapshot());
    let _ = app.emit(STATE_EVENT, snapshot.clone());
    snapshot
}

fn browser_window<R: Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    app.get_webview_window(WEB_BROWSER_WINDOW_LABEL)
}

#[cfg(not(target_os = "linux"))]
fn place<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>) -> Result<(), String> {
    let Some(bounds) = state(app).with(|model| model.bounds) else {
        return Ok(());
    };
    let main = app
        .get_webview_window(MAIN_WINDOW_LABEL)
        .ok_or_else(|| "Main window is not available".to_string())?;
    let origin = main.inner_position().map_err(|e| e.to_string())?;
    let (x, y, width, height) = screen_rect((origin.x, origin.y), bounds);
    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(|e| e.to_string())?;
    window
        .set_size(PhysicalSize::new(width, height))
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
type EmbedDone = tokio::sync::oneshot::Receiver<Result<(), String>>;

/// Pane rect in GTK logical pixels: `bounds` are physical (CSS x `devicePixelRatio`).
#[cfg(target_os = "linux")]
pub(crate) fn logical_rect(bounds: PaneBounds, scale: f64) -> (i32, i32, i32, i32) {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let x = (bounds.x / scale).round() as i32;
    let y = (bounds.y / scale).round() as i32;
    let width = ((bounds.width / scale).round() as i32).max(1);
    let height = ((bounds.height / scale).round() as i32).max(1);
    (x, y, width, height)
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
struct EmbedLog(&'static str);

#[cfg(target_os = "linux")]
enum Focus<T> {
    Skip,
    Missing,
    Transfer(T),
}

#[cfg(target_os = "linux")]
impl EmbedLog {
    fn record(self, stage: &str, outcome: &str) {
        let at = std::time::UNIX_EPOCH
            .elapsed()
            .unwrap_or_default()
            .as_millis();
        log::info!(
            "[main-embed] label=main atMs={at} operation={} stage={stage} outcome={outcome}",
            self.0
        );
    }

    fn step<T>(self, stage: &str, action: impl FnOnce() -> T) -> T {
        self.record(stage, "before");
        let result = action();
        self.record(stage, "done");
        result
    }

    fn hide_page<T: FnOnce()>(
        self,
        attached: impl FnOnce() -> bool,
        focus: impl FnOnce() -> Result<Focus<T>, String>,
        hide: impl FnOnce(),
    ) -> Result<(), String> {
        self.record("gtk", "entry");
        if !attached() {
            self.record("page-hide", "skip");
            return Ok(());
        }
        match focus()? {
            Focus::Skip => self.record("focus-transfer", "skip"),
            Focus::Missing => {
                self.record("focus-transfer", "missing");
                log::warn!("[web-browser] main webview not found for focus");
            }
            Focus::Transfer(action) => self.step("focus-transfer", action),
        }
        self.step("page-hide", hide);
        Ok(())
    }

    fn overlay<T>(
        self,
        remove: impl FnOnce(),
        wrap: impl FnOnce() -> T,
        restore: Option<impl FnOnce()>,
    ) -> T {
        self.step("vbox-remove", remove);
        let overlay = self.step("vbox-wrap", wrap);
        if let Some(restore) = restore {
            self.step("focus-restore", restore);
        } else {
            self.record("focus-restore", "skip");
        }
        overlay
    }

    fn attach(self, detach: Option<impl FnOnce()>, attach: impl FnOnce()) {
        if let Some(detach) = detach {
            self.step("page-detach", detach);
        }
        self.step("page-attach", attach);
    }

    fn enter(self, attached: bool, visible: bool) {
        if !attached || !visible {
            self.record("gtk", "entry");
        }
    }

    fn show_page(self, attached: bool, visible: bool, show: impl FnOnce()) {
        if attached && visible {
            show();
        } else {
            self.step("page-show", show);
        }
    }

    fn complete(self, result: Result<(), String>) -> Result<(), String> {
        if result.is_err() {
            self.record("gtk", "error");
        }
        result
    }

    fn scale(self, result: Result<f64, impl ToString>) -> Result<f64, String> {
        result.map_err(|e| {
            self.record("scale", "error");
            e.to_string()
        })
    }

    fn lookup<T>(self, main: Option<T>) -> Result<T, String> {
        main.ok_or_else(|| {
            self.record("lookup", "main-absent");
            "Main window is not available".to_string()
        })
    }

    fn dispatch<T>(self, result: Result<T, String>) -> Result<T, String> {
        if result.is_err() {
            self.record("dispatch", "error");
        } else if self.0 == "hide" {
            self.record("dispatch", "accepted");
        }
        result
    }

    fn hide<T>(
        self,
        page: Option<T>,
        main: Option<T>,
        send: impl FnOnce(T, T) -> Result<(), String>,
    ) -> Result<(), String> {
        match (page, main) {
            (Some(page), Some(main)) => {
                self.record("dispatch", "before");
                return send(main, page);
            }
            (page, main) => {
                if page.is_none() {
                    self.record("lookup", "browser-absent");
                }
                if main.is_none() {
                    self.record("lookup", "main-absent");
                }
                self.record("dispatch", "skip");
            }
        }
        Ok(())
    }

    async fn finish(
        self,
        result: Result<Option<EmbedDone>, String>,
        rollback: impl FnOnce(),
    ) -> Result<(), String> {
        let outcome = match result {
            Ok(Some(done)) => done.await.unwrap_or_else(|_| {
                self.record("await", "callback-dropped");
                Err("embed callback dropped".into())
            }),
            Ok(None) => Ok(()),
            Err(e) => Err(e),
        };
        if outcome.is_err() {
            rollback();
        }
        outcome
    }
}

/// Wayland cannot position a toplevel, so on Linux the page is laid over
/// the pane inside `main`'s own `GtkWindow` (see `embed_in_main`).
#[cfg(target_os = "linux")]
fn place<R: Runtime>(
    trace: EmbedLog,
    app: &AppHandle<R>,
    window: &WebviewWindow<R>,
) -> Result<Option<EmbedDone>, String> {
    let Some(bounds) = state(app).with(|model| model.bounds) else {
        return Ok(None);
    };
    let main = trace.lookup(app.get_webview_window(MAIN_WINDOW_LABEL))?;
    let scale = trace.scale(main.scale_factor())?;
    Ok(Some(embed(
        trace,
        &main,
        window,
        Some(logical_rect(bounds, scale)),
    )?))
}

/// Runs `embed_in_main` on the GTK main thread; `rect` `None` hides the page.
#[cfg(target_os = "linux")]
fn embed<R: Runtime>(
    trace: EmbedLog,
    main: &WebviewWindow<R>,
    window: &WebviewWindow<R>,
    rect: Option<(i32, i32, i32, i32)>,
) -> Result<EmbedDone, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let main = main.clone();
    trace.dispatch(
        window
            .with_webview(move |platform| {
                let result = trace.complete(embed_in_main(trace, &main, &platform.inner(), rect));
                if let Err(e) = &result {
                    log::warn!("[web-browser] embed failed: {e}");
                }
                let _ = tx.send(result);
            })
            .map_err(|e| e.to_string()),
    )?;
    Ok(rx)
}

/// Wraps `main`'s vbox in a `GtkOverlay` (once); the overlay places the page's
/// `WebKitWebView` at `rect` (logical pixels relative to `main`) through its
/// `get-child-position` signal.
#[cfg(target_os = "linux")]
fn embed_in_main<R: Runtime>(
    trace: EmbedLog,
    main: &WebviewWindow<R>,
    page: &webkit2gtk::WebView,
    rect: Option<(i32, i32, i32, i32)>,
) -> Result<(), String> {
    let Some((x, y, width, height)) = rect else {
        return trace.hide_page(
            || page.parent().is_some_and(|p| p.is::<gtk::Overlay>()),
            || {
                let gw = main.gtk_window().map_err(|e| e.to_string())?;
                if gw.focused_widget().as_ref() != Some(page.upcast_ref::<gtk::Widget>()) {
                    return Ok(Focus::Skip);
                }
                let view = main.default_vbox().ok().and_then(|vbox| {
                    vbox.children()
                        .into_iter()
                        .find_map(|child| child.downcast::<webkit2gtk::WebView>().ok())
                });
                Ok(match view {
                    Some(view) => Focus::Transfer(move || view.grab_focus()),
                    None => Focus::Missing,
                })
            },
            || page.hide(),
        );
    };
    let gw = main.gtk_window().map_err(|e| e.to_string())?;
    let existing = gw.child().and_then(|c| c.downcast::<gtk::Overlay>().ok());
    let attached = existing
        .as_ref()
        .is_some_and(|o| page.parent().as_ref() == Some(o.upcast_ref::<gtk::Widget>()));
    let visible = page.is_visible();
    trace.enter(attached, visible);
    let overlay = match existing {
        Some(overlay) => overlay,
        None => {
            let saved = gw.focused_widget();
            let vbox = main.default_vbox().map_err(|e| e.to_string())?;
            trace.overlay(
                || gw.remove(&vbox),
                || {
                    let overlay = gtk::Overlay::new();
                    overlay.add(&vbox);
                    // GTK keeps an overlay child's margins outside its window
                    // (gtkoverlay.c, gtk_overlay_compute_child_allocation), so the page
                    // lands at (margin_start, margin_top) with its size request.
                    overlay.connect_get_child_position(|_, child| {
                        if !child.is::<webkit2gtk::WebView>() {
                            return None;
                        }
                        Some(gtk::gdk::Rectangle::new(
                            0,
                            0,
                            child.margin_start().saturating_add(child.width_request()),
                            child.margin_top().saturating_add(child.height_request()),
                        ))
                    });
                    gw.add(&overlay);
                    overlay.show();
                    overlay
                },
                saved.map(|widget| move || widget.grab_focus()),
            )
        }
    };
    if page.parent().as_ref() != Some(overlay.upcast_ref::<gtk::Widget>()) {
        let detach = page
            .parent()
            .and_then(|p| p.downcast::<gtk::Container>().ok())
            .map(|parent| move || parent.remove(page));
        trace.attach(detach, || overlay.add_overlay(page));
        page.set_halign(gtk::Align::Fill);
        page.set_valign(gtk::Align::Fill);
        page.set_no_show_all(true);
        page.set_direction(gtk::TextDirection::Ltr);
    }
    page.set_margin_start(x);
    page.set_margin_top(y);
    page.set_size_request(width, height);
    page.queue_resize();
    trace.show_page(attached, visible, || page.show());
    Ok(())
}

/// Follows the main window: the owned browser window does not move with it.
fn follow_main<R: Runtime>(app: &AppHandle<R>, main: &WebviewWindow<R>) {
    if state(app).with(|model| std::mem::replace(&mut model.main_listener, true)) {
        return;
    }
    let app = app.clone();
    main.on_window_event(move |event| {
        let relevant = matches!(
            event,
            WindowEvent::Moved(_)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
        );
        if !relevant || !state(&app).with(|model| model.visible) {
            return;
        }
        if let Some(window) = browser_window(&app) {
            #[cfg(target_os = "linux")]
            let result = place(EmbedLog("placement"), &app, &window);
            #[cfg(not(target_os = "linux"))]
            let result = place(&app, &window);
            if let Err(e) = result {
                log::warn!("[web-browser] reposition failed: {e}");
            }
        }
    });
}

fn board_page_address(url: &Url) -> Option<SocketAddr> {
    if url.scheme() != "http"
        || url.path() != "/"
        || url.query_pairs().find(|(key, _)| key == "window")?.1 != "questions"
    {
        return None;
    }
    let host = url.host_str()?.trim_matches(['[', ']']);
    Some(SocketAddr::new(
        host.parse::<IpAddr>().ok()?,
        url.port_or_known_default()?,
    ))
}

/// Address where this app is serving the question board now.
fn served_board_address<R: Runtime>(app: &AppHandle<R>) -> Option<SocketAddr> {
    let server = app.try_state::<WebServerHandle>()?.snapshot();
    if server.lifecycle != WebServerLifecycle::Running {
        return None;
    }
    let (bind, port) = server.endpoint?;
    board_address(&bind, port)
}

fn record_page_load<R: Runtime>(app: &AppHandle<R>, url: &Url, event: PageLoadEvent) {
    let started = matches!(event, PageLoadEvent::Started);
    let served = served_board_address(app);
    let board = board_page_address(url).filter(|address| served == Some(*address));
    state(app).with(|model| {
        model.url = Some(url.to_string());
        model.loading = started;
        // `Started` is the commit: before it the old page is still on screen.
        if started {
            model.board = board;
        }
    });
    if let Some(page) = app.try_state::<AutomationPage>() {
        page.page_load(
            matches!(event, PageLoadEvent::Started),
            board_page_address(url),
        );
    }
    publish(app);
}

fn record_title<R: Runtime>(app: &AppHandle<R>, title: String) {
    state(app).with(|model| model.title = title);
    publish(app);
}

/// Where a link that asks for a new window opens.
#[derive(Debug, PartialEq, Eq)]
enum NewWindowTarget {
    DefaultBrowser,
    InPlace,
    Refused,
}

/// Links of this app's question board leave the in-app browser, so the board stays loaded.
/// On any other page they load in place: one browser, one page.
fn new_window_target<R: Runtime>(
    app: &AppHandle<R>,
    url: &Url,
    dev_url: Option<&Url>,
) -> NewWindowTarget {
    if state(app).with(|model| model.board.is_some()) {
        return match url.scheme() {
            "http" | "https" => NewWindowTarget::DefaultBrowser,
            _ => NewWindowTarget::Refused,
        };
    }
    if is_app_origin(url, dev_url) {
        NewWindowTarget::Refused
    } else {
        NewWindowTarget::InPlace
    }
}

/// Off the UI thread: the system launcher can take a moment to answer.
fn open_in_default_browser(url: Url) {
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = open_external_url(url.into()) {
            log::warn!("[web-browser] {e}");
        }
    });
}

fn create_window<R: Runtime>(app: &AppHandle<R>) -> Result<WebviewWindow<R>, String> {
    let main = app
        .get_webview_window(MAIN_WINDOW_LABEL)
        .ok_or_else(|| "Main window is not available".to_string())?;
    let url = state(app).with(|model| model.url.clone());
    let url = browser_url(app, url.as_deref().unwrap_or(DEFAULT_URL))?;
    let dev = dev_url(app);
    let nav_dev = dev.clone();
    let (load_app, title_app, popup_app) = (app.clone(), app.clone(), app.clone());
    let window =
        WebviewWindowBuilder::new(app, WEB_BROWSER_WINDOW_LABEL, WebviewUrl::External(url))
            .instance_data_dir(crate::config::webview_data_dir())
            .title("Web Browser")
            .parent(&main)
            .map_err(|e| e.to_string())?
            .decorations(false)
            .shadow(false)
            .resizable(false)
            .skip_taskbar(true)
            .focused(false)
            .visible(false)
            .on_page_load(move |_, payload| {
                record_page_load(&load_app, payload.url(), payload.event());
            })
            .on_document_title_changed(move |_, title| record_title(&title_app, title))
            // Never load the app's own origin, whatever the page does.
            .on_navigation(move |url| !is_app_origin(url, nav_dev.as_ref()))
            .on_new_window(move |url, _| {
                match new_window_target(&popup_app, &url, dev.as_ref()) {
                    NewWindowTarget::DefaultBrowser => open_in_default_browser(url),
                    NewWindowTarget::Refused => {
                        log::warn!("[web-browser] refused window.open to {url}");
                    }
                    NewWindowTarget::InPlace => {
                        if let Some(window) = browser_window(&popup_app) {
                            let _ = window.navigate(url);
                        }
                    }
                }
                NewWindowResponse::Deny
            })
            .build()
            .map_err(|e| e.to_string())?;
    follow_main(app, &main);
    Ok(window)
}

/// Sets the URL from a user or agent. Loads it when the window exists;
/// otherwise the next `web_browser_show` opens it.
pub(crate) fn navigate_to<R: Runtime>(
    app: &AppHandle<R>,
    input: &str,
) -> Result<WebBrowserSnapshot, String> {
    let url = browser_url(app, input)?;
    state(app).with(|model| {
        model.url = Some(url.to_string());
        model.title.clear();
    });
    if let Some(window) = browser_window(app) {
        window.navigate(url).map_err(|e| e.to_string())?;
    }
    Ok(publish(app))
}

/// Agent navigation: like `navigate_to`, and asks the frontend to show the
/// browser view when it is hidden.
pub(crate) fn agent_navigate<R: Runtime>(
    app: &AppHandle<R>,
    input: &str,
) -> Result<WebBrowserSnapshot, String> {
    let snapshot = navigate_to(app, input)?;
    if !snapshot.visible {
        let _ = app.emit(OPEN_REQUESTED_EVENT, snapshot.clone());
    }
    Ok(snapshot)
}

/// Reloads the current page. Errors when the browser has never been opened.
pub(crate) fn reload<R: Runtime>(app: &AppHandle<R>) -> Result<WebBrowserSnapshot, String> {
    let window = browser_window(app).ok_or_else(|| "web browser is not open".to_string())?;
    window.reload().map_err(|e| e.to_string())?;
    Ok(state(app).with(|model| model.snapshot()))
}

pub(crate) fn snapshot<R: Runtime>(app: &AppHandle<R>) -> WebBrowserSnapshot {
    state(app).with(|model| model.snapshot())
}

/// Shows the browser over the pane at `bounds`, creating it on first use.
/// Called again on every pane resize.
#[tauri::command]
pub async fn web_browser_show(
    app: AppHandle,
    bounds: PaneBounds,
) -> Result<WebBrowserSnapshot, String> {
    let was_visible = state(&app).with(|model| {
        model.bounds = Some(bounds);
        std::mem::replace(&mut model.visible, true)
    });
    let window = match browser_window(&app) {
        Some(window) => window,
        None => create_window(&app)?,
    };
    #[cfg(not(target_os = "linux"))]
    place(&app, &window)?;
    #[cfg(target_os = "linux")]
    {
        let _ = was_visible; // Linux never shows the browser toplevel.
        let trace = EmbedLog("show");
        trace
            .finish(place(trace, &app, &window), || {
                state(&app).with(|model| model.visible = false);
                publish(&app);
            })
            .await?;
    }
    #[cfg(not(target_os = "linux"))]
    if !was_visible {
        // Windows activates a window on show; keep the keyboard in the app
        // when it had it (e.g. reappearing after a menu or modal closes).
        let main = app.get_webview_window(MAIN_WINDOW_LABEL);
        let main_focused = main
            .as_ref()
            .is_some_and(|m| m.is_focused().unwrap_or(false));
        window.show().map_err(|e| e.to_string())?;
        if let Some(main) = main.filter(|_| main_focused) {
            let _ = main.set_focus();
        }
    }
    Ok(publish(&app))
}

/// Hides the browser window; the page stays loaded for the next show.
#[tauri::command]
pub fn web_browser_hide(app: AppHandle) -> Result<WebBrowserSnapshot, String> {
    state(&app).with(|model| model.visible = false);
    #[cfg(not(target_os = "linux"))]
    if let Some(window) = browser_window(&app) {
        window.hide().map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    EmbedLog("hide").hide(
        browser_window(&app),
        app.get_webview_window(MAIN_WINDOW_LABEL),
        |main, window| embed(EmbedLog("hide"), &main, &window, None).map(drop),
    )?;
    Ok(publish(&app))
}

#[tauri::command]
pub fn web_browser_navigate(app: AppHandle, url: String) -> Result<WebBrowserSnapshot, String> {
    navigate_to(&app, &url)
}

/// `delta` -1 goes back, 1 goes forward.
#[tauri::command]
pub fn web_browser_go(app: AppHandle, delta: i32) -> Result<(), String> {
    let window = browser_window(&app).ok_or_else(|| "web browser is not open".to_string())?;
    window
        .eval(history_script(delta))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn web_browser_reload(app: AppHandle) -> Result<WebBrowserSnapshot, String> {
    reload(&app)
}

#[tauri::command]
pub fn web_browser_snapshot(app: AppHandle) -> WebBrowserSnapshot {
    snapshot(&app)
}

#[cfg(test)]
mod tests;
