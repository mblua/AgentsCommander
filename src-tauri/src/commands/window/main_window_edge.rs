//! Tells the main page where the mouse is near the sides of the window, on Linux.
//! There, the border that resizes an undecorated window keeps the mouse from the page, and
//! `WebKit` does not report that it left. GTK gives every event first to the general `event`
//! signal: this module only listens to it and never stops an event.

use crate::window::MAIN_WINDOW_LABEL;
use gtk::gdk::{CrossingMode, Event, EventCrossing, EventType, InputSource, NotifyType};
use gtk::glib::Propagation;
use gtk::prelude::{DeviceExt, WidgetExt};
use std::cell::Cell;
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow};

/// The page listens to it in `src/shared/window-edge.ts`.
const EDGE_EVENT: &str = "main_window_edge";
/// It covers the border that resizes the window, 5 px per unit of scale, up to scale 3.
const EDGE_BAND_PX: f64 = 16.0;

/// A place on the page, as a fraction of its width and height: the zoom does not change it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
struct EdgePoint {
    x: f64,
    y: f64,
    /// Near the left or the right side.
    edge: bool,
}

/// The place of the mouse, or `None` when the page has no size yet.
fn edge_point((x, y): (f64, f64), (width, height): (f64, f64)) -> Option<EdgePoint> {
    (width > 0.0 && height > 0.0).then(|| EdgePoint {
        x: x / width,
        y: y / height,
        edge: x < EDGE_BAND_PX || x >= width - EDGE_BAND_PX,
    })
}

/// A grab and a child widget also report an exit, with the mouse still over the page.
fn is_exit(mode: CrossingMode, detail: NotifyType) -> bool {
    !matches!(mode, CrossingMode::Grab | CrossingMode::GtkGrab) && detail != NotifyType::Inferior
}

/// The rail does not follow a finger or a pen.
fn is_mouse(source: Option<InputSource>) -> bool {
    !matches!(
        source,
        Some(InputSource::Touchscreen | InputSource::Pen | InputSource::Eraser)
    )
}

/// Whether the page follows the notices and not its own moves.
#[derive(Default)]
struct PageFollows(Cell<bool>);

impl PageFollows {
    /// The mouse is at `point`, or out of the window. The first point back inside is also sent,
    /// and again if it failed: without it the page would go on ignoring its own moves.
    fn tell(&self, point: Option<EdgePoint>, send: impl FnOnce(Option<EdgePoint>) -> bool) {
        let over = point.is_none_or(|point| point.edge);
        if over || self.0.get() {
            let sent = send(point);
            self.0.set(over || !sent);
        }
    }
}

/// Tells what an event says about the mouse, if it says anything.
fn hear(page: &impl WidgetExt, event: &Event, tell: impl FnOnce(Option<EdgePoint>)) {
    if !is_mouse(event.source_device().map(|device| device.source())) {
        return;
    }
    match event.event_type() {
        EventType::MotionNotify | EventType::EnterNotify => {
            let size = (page.allocated_width(), page.allocated_height());
            let point = event
                .coords()
                .and_then(|place| edge_point(place, (size.0.into(), size.1.into())));
            // Without a point the mouse is not out: there is nothing to tell.
            if point.is_some() {
                tell(point);
            }
        }
        EventType::LeaveNotify => {
            if event
                .downcast_ref::<EventCrossing>()
                .is_some_and(|crossing| is_exit(crossing.mode(), crossing.detail()))
            {
                tell(None);
            }
        }
        _ => {}
    }
}

fn send<R: Runtime>(app: &AppHandle<R>, point: Option<EdgePoint>) -> bool {
    app.emit_to(MAIN_WINDOW_LABEL, EDGE_EVENT, point)
        .inspect_err(|error| log::debug!("[main-edge] notice not sent: {error}"))
        .is_ok()
}

/// Starts the notices of a main window that was just created.
pub(crate) fn attach<R: Runtime>(window: &WebviewWindow<R>) {
    let app = window.app_handle().clone();
    let attached = window.with_webview(move |platform| {
        let follows = PageFollows::default();
        platform.inner().connect_event(move |page, event| {
            hear(page, event, |point| {
                follows.tell(point, |point| send(&app, point));
            });
            Propagation::Proceed
        });
    });
    if let Err(error) = attached {
        log::warn!("[main-edge] the page will not know about the window border: {error}");
    }
}

#[cfg(test)]
mod tests;
