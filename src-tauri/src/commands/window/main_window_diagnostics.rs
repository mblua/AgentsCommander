//! Last native observations for the main window. No widget crosses the UI boundary.
#[cfg(all(test, target_os = "linux"))]
use gtk::prelude::ObjectExt;
#[cfg(target_os = "linux")]
use gtk::prelude::{GtkWindowExt, WidgetExt};
use std::sync::{
    atomic::{AtomicU64, Ordering::SeqCst},
    Arc, Mutex, PoisonError,
};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

#[derive(Default)]
pub(crate) struct MainWindowDiagnostics(Arc<Storage>);

pub(crate) fn register<R: Runtime>(app: &impl Manager<R>) {
    app.manage(MainWindowDiagnostics::default());
}

#[derive(Default)]
struct Storage {
    generation: AtomicU64,
    last: Mutex<Snapshot>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Fields {
    visible: Option<bool>,
    mapped: Option<bool>,
    minimized: Option<bool>,
    focused: Option<bool>,
}

fn bit(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "true",
        Some(false) => "false",
        None => "unknown",
    }
}

impl std::fmt::Display for Fields {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "visible={} mapped={} minimized={} focused={}",
            bit(self.visible),
            bit(self.mapped),
            bit(self.minimized),
            bit(self.focused)
        )
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Observation {
    source: &'static str,
    event: &'static str,
    flags: Option<(u32, u32)>,
    fields: Fields,
}

#[derive(Default, Clone, Copy)]
struct Snapshot {
    generation: u64,
    last: Observation,
    sampled: Option<u64>,
}

fn number(value: Option<u64>) -> String {
    value.map_or_else(|| "unknown".into(), |n| n.to_string())
}

fn now() -> u64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_millis() as u64
}

impl Snapshot {
    fn destroyed(self) -> bool {
        self.last.event == "destroy"
    }

    fn details(self) -> String {
        let status = match self.last.event {
            "destroy" => "destroyed",
            "unavailable" => "unavailable",
            _ if self.sampled.is_none() => "unknown",
            _ => "observed",
        };
        format!(
            "generation={} status={status} {} sampledAtMs={}",
            self.generation,
            self.last.fields,
            number(self.sampled)
        )
    }

    fn native(self, source: &str, event: &str, previous: Fields) -> String {
        let (changed, state) = self.last.flags.unzip();
        #[cfg(target_os = "linux")]
        let flags = self
            .last
            .flags
            .map(|(mask, state)| {
                use gtk::gdk::WindowState;
                let changed = WindowState::from_bits_truncate(mask);
                let current = WindowState::from_bits_truncate(state);
                format!(
                    "iconifiedChanged={} withdrawn={} focusedChanged={}",
                    changed.contains(WindowState::ICONIFIED),
                    current.contains(WindowState::WITHDRAWN),
                    changed.contains(WindowState::FOCUSED)
                )
            })
            .unwrap_or_default();
        #[cfg(not(target_os = "linux"))]
        let flags = "";
        format!(
            "[main-native] label=main atMs={} source={source} event={event} {} \
             changed={} state={} previousVisible={} previousMapped={} \
             previousMinimized={} previousFocused={} {flags}",
            now(),
            self.details(),
            number(changed.map(u64::from)),
            number(state.map(u64::from)),
            bit(previous.visible),
            bit(previous.mapped),
            bit(previous.minimized),
            bit(previous.focused)
        )
    }
}

fn emit(line: String) {
    log::info!("{line}");
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RendererEvent {
    label: String,
    at_ms: u64,
    caller: String,
    action: String,
    #[serde(default, deserialize_with = "present_state")]
    state: Option<String>,
}

// Only omission means no state. Explicit null is invalid.
fn present_state<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    serde::Deserialize::deserialize(d).map(Some)
}

fn renderer_line(payload: &str) -> Option<String> {
    if payload.len() > 512 || !payload.trim_start().starts_with('{') {
        return None;
    }
    let RendererEvent {
        label,
        at_ms,
        caller,
        action,
        state,
    } = serde_json::from_str(payload).ok()?;
    if label != "main" || !(1..=9_007_199_254_740_991).contains(&at_ms) {
        return None;
    }
    let (kind, suffix) = match (caller.as_str(), action.as_str(), state.as_deref()) {
        ("Titlebar", "minimize" | "maximize" | "unmaximize" | "close", None)
        | ("WindowErrorBoundary", "destroy", None)
        | ("WindowAPI.focusMain" | "WindowAPI.ensureTerminal", "show", None) => ("call", ""),
        ("MainPage", "pagehide" | "visibilitychange", Some("visible")) => {
            ("page", " state=visible")
        }
        ("MainPage", "pagehide" | "visibilitychange", Some("hidden")) => ("page", " state=hidden"),
        _ => return None,
    };
    Some(format!(
        "[main-{kind}] label=main atMs={at_ms} caller={caller} action={action}{suffix} \
         source=renderer"
    ))
}

pub(crate) fn register_listener<R: Runtime>(app: &tauri::App<R>) {
    listen_with(app, emit);
}

fn listen_with<R: Runtime>(app: &tauri::App<R>, sink: impl Fn(String) + Send + Sync + 'static) {
    use tauri::Listener;

    app.listen("main-window-diagnostic", move |event| {
        if let Some(line) = renderer_line(event.payload()) {
            sink(line);
        }
    });
}

impl Storage {
    fn begin(&self) -> u64 {
        let mut guard = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let generation = self.generation.fetch_add(1, SeqCst) + 1;
        let pending = Snapshot {
            generation,
            ..Default::default()
        };
        *guard = pending;
        drop(guard);
        emit(pending.native("build", "attach-pending", Fields::default()));
        generation
    }

    fn snapshot(&self) -> Snapshot {
        let before = self.generation.load(SeqCst);
        let copy = self.last.try_lock().ok().map(|s| *s);
        let generation = self.generation.load(SeqCst);
        copy.filter(|s| before == generation && s.generation == generation)
            .unwrap_or(Snapshot {
                generation,
                ..Default::default()
            })
    }

    #[cfg(target_os = "linux")]
    fn active(&self, generation: u64) -> bool {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        generation != 0 && last.generation == generation && !last.destroyed()
    }

    fn record(&self, generation: u64, last: Observation) {
        let mut guard = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if generation != guard.generation || guard.destroyed() || last == guard.last {
            return;
        }
        let previous = guard.last.fields;
        let snapshot = Snapshot {
            generation,
            last,
            sampled: Some(now()),
        };
        *guard = snapshot;
        drop(guard);
        emit(snapshot.native(last.source, last.event, previous));
    }

    #[cfg(target_os = "linux")]
    fn signal(
        &self,
        generation: u64,
        source: &'static str,
        event: &'static str,
        mut fields: Fields,
        flags: Option<(u32, u32)>,
    ) {
        if let Some((_, bits)) = flags {
            use gtk::gdk::WindowState;
            let state = WindowState::from_bits_truncate(bits);
            fields.minimized = Some(state.contains(WindowState::ICONIFIED));
            fields.focused = Some(state.contains(WindowState::FOCUSED));
        }
        self.record(
            generation,
            Observation {
                source,
                event,
                fields,
                flags,
            },
        );
    }

    #[cfg(target_os = "linux")]
    fn unavailable(&self, generation: u64) {
        self.record(
            generation,
            Observation {
                source: "attach",
                event: "unavailable",
                ..Default::default()
            },
        );
    }
}

fn storage<R: Runtime>(app: &AppHandle<R>) -> Option<Arc<Storage>> {
    app.try_state::<MainWindowDiagnostics>()
        .map(|s| s.0.clone())
}

pub(crate) fn show_request<R: Runtime>(app: &AppHandle<R>) {
    let snapshot = storage(app).map(|s| s.snapshot()).unwrap_or_default();
    emit(snapshot.native("command", "show-request", snapshot.last.fields));
}

fn attachment<R: Runtime>(app: &AppHandle<R>) -> Option<Arc<Storage>> {
    storage(app).or_else(|| {
        let missing = Snapshot {
            last: Observation {
                event: "unavailable",
                ..Default::default()
            },
            ..Default::default()
        };
        emit(missing.native("attach", "unavailable", Fields::default()));
        None
    })
}

pub(crate) fn attach<R: Runtime>(window: &WebviewWindow<R>) {
    let Some(store) = attachment(window.app_handle()) else {
        return;
    };
    let generation = store.begin();
    #[cfg(target_os = "linux")]
    {
        let app = window.app_handle().clone();
        let weak = Arc::downgrade(&store);
        if window
            .run_on_main_thread(move || {
                let Some(store) = weak.upgrade() else { return };
                if !store.active(generation) {
                    return;
                }
                match app
                    .get_webview_window("main")
                    .and_then(|w| w.gtk_window().ok())
                {
                    Some(widget) => bind(&widget, &store, generation),
                    None => store.unavailable(generation),
                }
            })
            .is_err()
        {
            store.unavailable(generation);
        }
    }
    #[cfg(not(target_os = "linux"))]
    store.record(
        generation,
        Observation {
            source: "tauri",
            event: "seed",
            fields: Fields {
                visible: window.is_visible().ok(),
                focused: window.is_focused().ok(),
                minimized: window.is_minimized().ok(),
                mapped: None,
            },
            flags: None,
        },
    );
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn native_event(app: &AppHandle, event: &tauri::RunEvent) {
    let tauri::RunEvent::WindowEvent { label, event, .. } = event else {
        return;
    };
    if label != "main" {
        return;
    }
    let Some(store) = storage(app) else { return };
    let snapshot = store.snapshot();
    if snapshot.generation == 0 {
        return;
    }
    let mut fields = snapshot.last.fields;
    let event = match event {
        tauri::WindowEvent::Focused(focused) => {
            fields.focused = Some(*focused);
            if *focused {
                "focus-in"
            } else {
                "focus-out"
            }
        }
        tauri::WindowEvent::Destroyed => {
            fields = Fields::default();
            "destroy"
        }
        _ => return,
    };
    store.record(
        snapshot.generation,
        Observation {
            source: "tauri",
            event,
            fields,
            flags: None,
        },
    );
}

#[cfg(target_os = "linux")]
fn read(widget: &gtk::ApplicationWindow) -> Fields {
    Fields {
        visible: Some(gtk::prelude::WidgetExt::is_visible(widget)),
        mapped: Some(widget.is_mapped()),
        focused: Some(widget.is_active()),
        minimized: widget
            .window()
            .map(|w| w.state().contains(gtk::gdk::WindowState::ICONIFIED)),
    }
}

#[cfg(target_os = "linux")]
fn bind(widget: &gtk::ApplicationWindow, store: &Arc<Storage>, generation: u64) {
    if !store.active(generation) {
        return;
    }
    let weak = Arc::downgrade(store);
    let observe =
        move |widget: &gtk::ApplicationWindow, source, event, flags: Option<(u32, u32)>| {
            let Some(store) = weak.upgrade() else { return };
            if !store.active(generation) {
                return;
            }
            let fields = if event == "destroy" {
                Fields::default()
            } else {
                read(widget)
            };
            store.signal(generation, source, event, fields, flags);
        };
    macro_rules! signal {
        ($method:ident,$name:literal) => {{
            let observe = observe.clone();
            widget.$method(move |w| observe(w, "gtk", $name, None));
        }};
    }
    signal!(connect_show, "show");
    signal!(connect_hide, "hide");
    signal!(connect_map, "map");
    signal!(connect_unmap, "unmap");
    signal!(connect_realize, "realize");
    signal!(connect_unrealize, "unrealize");
    signal!(connect_destroy, "destroy");
    let focus_in = observe.clone();
    widget.connect_focus_in_event(move |w, _| {
        focus_in(w, "gtk", "focus-in", None);
        gtk::glib::Propagation::Proceed
    });
    let focus_out = observe.clone();
    widget.connect_focus_out_event(move |w, _| {
        focus_out(w, "gtk", "focus-out", None);
        gtk::glib::Propagation::Proceed
    });
    let window_state = observe.clone();
    widget.connect_window_state_event(move |w, e| {
        let flags = (e.changed_mask().bits(), e.new_window_state().bits());
        window_state(w, "gtk", "window-state-event", Some(flags));
        gtk::glib::Propagation::Proceed
    });
    observe(widget, "gtk", "seed", None);
    widget.connect_event(move |w, e| {
        use gtk::gdk::{EventFocus, EventType, EventWindowState};
        let mut flags = None;
        let event = match e.event_type() {
            EventType::Map => "map",
            EventType::Unmap => "unmap",
            EventType::Delete => "delete",
            EventType::Destroy => "surface-destroy",
            EventType::FocusChange => {
                if e.downcast_ref::<EventFocus>().is_some_and(|f| f.is_in()) {
                    "focus-in"
                } else {
                    "focus-out"
                }
            }
            EventType::WindowState => {
                flags = e
                    .downcast_ref::<EventWindowState>()
                    .map(|s| (s.changed_mask().bits(), s.new_window_state().bits()));
                "window-state-event"
            }
            _ => return gtk::glib::Propagation::Proceed,
        };
        observe(w, "gdk", event, flags);
        gtk::glib::Propagation::Proceed
    });
}

pub(crate) fn silence<R: Runtime>(app: &AppHandle<R>, episode: u64) {
    #[cfg(target_os = "linux")]
    {
        let host = app.clone();
        opening(
            storage(app),
            episode,
            |job| app.run_on_main_thread(job).is_ok(),
            move || {
                host.get_webview_window("main")?
                    .gtk_window()
                    .ok()
                    .map(|w| read(&w))
            },
        );
    }
    #[cfg(not(target_os = "linux"))]
    immediate(storage(app).as_deref(), episode);
}

fn immediate(store: Option<&Storage>, episode: u64) -> u64 {
    let snapshot = store.map(Storage::snapshot).unwrap_or_default();
    let age = number(snapshot.sampled.map(|at| episode.saturating_sub(at)));
    emit(format!(
        "[main-silence] label=main atMs={episode} source=last-observed ageMs={age} {}",
        snapshot.details()
    ));
    snapshot.generation
}

#[cfg(target_os = "linux")]
fn opening(
    store: Option<Arc<Storage>>,
    episode: u64,
    dispatch: impl FnOnce(Box<dyn FnOnce() + Send>) -> bool,
    current: impl FnOnce() -> Option<Fields> + Send + 'static,
) {
    let generation = immediate(store.as_deref(), episode);
    let report = move |outcome: &str, fields: Fields| {
        let at = now();
        emit(format!(
            "[main-sample] label=main episodeAtMs={episode} generation={generation} \
             sampledAtMs={at} atMs={at} outcome={outcome} {fields}"
        ));
    };
    let job = move || {
        let Some(store) = store else {
            return report("unavailable", Fields::default());
        };
        if !store.active(generation) {
            return report("stale", Fields::default());
        }
        let fields = current();
        if !store.active(generation) {
            report("stale", Fields::default());
        } else if let Some(fields) = fields {
            report("observed", fields);
        } else {
            report("unavailable", Fields::default());
        }
    };
    if !dispatch(Box::new(job)) {
        report("unavailable", Fields::default());
    }
}

#[cfg(test)]
mod tests;
