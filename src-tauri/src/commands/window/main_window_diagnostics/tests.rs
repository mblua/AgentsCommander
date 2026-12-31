use super::*;

fn observed(event: &'static str, visible: bool) -> Observation {
    Observation {
        source: "gtk",
        event,
        fields: Fields {
            visible: Some(visible),
            mapped: Some(visible),
            focused: Some(visible),
            minimized: Some(!visible),
        },
        flags: None,
    }
}

#[test]
fn registration_is_per_app() {
    let first = tauri::test::mock_app();
    let second = tauri::test::mock_app();
    assert!(storage(first.handle()).is_none());
    crate::register_main_window_diagnostics(&first);
    let a = storage(first.handle()).unwrap();
    let generation = a.begin();
    a.record(generation, observed("seed", true));
    crate::register_main_window_diagnostics(&first);
    crate::register_main_window_diagnostics(&second);
    assert!(Arc::ptr_eq(&a, &storage(first.handle()).unwrap()));
    assert_eq!(storage(second.handle()).unwrap().snapshot().generation, 0);
    assert_eq!(a.snapshot().last.fields.visible, Some(true));
}

#[cfg(target_os = "linux")]
#[test]
fn episode_evidence() {
    // Keep the recording logger out of the shared test process.
    if std::env::var_os("AC_5995_NATIVE_CHILD").is_none() {
        let exe = std::env::current_exe().unwrap();
        let isolated = exe
            .parent()
            .unwrap()
            .join(format!(".p01-{}", std::process::id()));
        let status = std::process::Command::new(exe)
            .env("AGENTSCOMMANDER_CONFIG_DIR", &isolated)
            .arg("main_window_diagnostics::tests::episode_evidence")
            .env("AC_5995_NATIVE_CHILD", "1")
            .status()
            .unwrap();
        let _ = std::fs::remove_dir(isolated);
        assert!(status.success());
        return;
    }
    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<String>>>);
    impl log::Log for Lines {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, r: &log::Record) {
            let line = r.args().to_string();
            if line.starts_with("[main-") {
                self.0.lock().unwrap().push(line);
            }
        }
        fn flush(&self) {}
    }
    let lines = Lines::default();
    log::set_boxed_logger(Box::new(lines.clone())).unwrap();
    log::set_max_level(log::LevelFilter::Info);
    let take = || std::mem::take(&mut *lines.0.lock().unwrap());
    let app = tauri::test::mock_app();
    assert!(attachment(app.handle()).is_none());
    let unavailable = take();
    assert_eq!(unavailable.len(), 1);
    assert!(unavailable[0].contains("event=unavailable generation=0 status=unavailable"));
    silence(app.handle(), 10);
    let missing = take();
    assert_eq!(missing.len(), 2);
    assert!(missing[0].contains("ageMs=unknown generation=0 status=unknown"));
    assert!(missing[1].contains("outcome=unavailable"));
    crate::register_main_window_diagnostics(&app);
    let store = storage(app.handle()).unwrap();
    let a = store.begin();
    store.record(a, observed("seed", true));
    for event in ["hide", "hide", "show", "hide"] {
        store.record(a, observed(event, event == "show"));
    }
    show_request(app.handle());
    let events = take();
    assert_eq!(events.len(), 6);
    for (line, event) in events.iter().zip([
        "attach-pending",
        "seed",
        "hide",
        "show",
        "hide",
        "show-request",
    ]) {
        assert!(
            line.contains(&format!("event={event} generation=1")),
            "{line}"
        );
    }
    assert!(events[2].contains("previousVisible=true"));
    let at = store.snapshot().sampled.unwrap() + 1000;
    silence(app.handle(), at);
    let registered = take();
    assert!(registered[0].contains("ageMs=1000 generation=1"));
    assert_eq!(registered.len(), 2, "mock UI runs one sample");
    assert!(registered[1].contains("[main-sample]"));
    let c = check_pending_samples(&store, &take);
    check_window_state(&store, c, &take);
}

#[cfg(target_os = "linux")]
fn check_pending_samples(store: &Arc<Storage>, take: &impl Fn() -> Vec<String>) -> u64 {
    let b = store.begin();
    let pending = store.snapshot();
    assert_eq!(pending.last.fields.visible, None);
    assert!(pending.sampled.is_none());
    let guard = store.last.lock().unwrap();
    assert_eq!(store.snapshot().generation, b);
    assert!(store.snapshot().sampled.is_none());
    let jobs = Mutex::new(Vec::new());
    let (first, reopened) = crate::loops::ipc_observer::drive_silence_openings(&|episode| {
        opening(
            Some(store.clone()),
            episode,
            |job| {
                jobs.lock().unwrap().push(job);
                true
            },
            || Some(observed("show", true).fields),
        );
    });
    let pending_lines = take();
    assert_eq!(
        pending_lines.len(),
        3,
        "pending plus one immediate line per opening"
    );
    for (line, episode) in pending_lines[1..].iter().zip([first, reopened]) {
        assert!(line.starts_with(&format!("[main-silence] label=main atMs={episode} ")));
        assert!(line.contains("ageMs=unknown generation=2 status=unknown"));
    }
    assert_ne!(first, reopened);
    let mut jobs = jobs.into_inner().unwrap();
    assert_eq!(jobs.len(), 2, "only two UI jobs despite probe 2");
    drop(guard);
    store.record(b, observed("seed", false));
    take();
    jobs.remove(0)();
    let late = take();
    assert_eq!(late.len(), 1);
    assert!(late[0].contains(&format!("episodeAtMs={first} generation=2")));
    assert!(late[0].contains("outcome=observed visible=true"));
    assert_eq!(store.snapshot().last.fields.visible, Some(false));
    let c = store.begin();
    store.record(b, observed("seed", true));
    assert!(store.snapshot().sampled.is_none());
    store.unavailable(c);
    store.record(c, observed("seed", false));
    assert_eq!(take().len(), 3);
    jobs.pop().unwrap()();
    let stale = take();
    assert_eq!(stale.len(), 1);
    assert!(stale[0].contains(&format!("episodeAtMs={reopened} generation=2")));
    assert!(stale[0].contains("outcome=stale visible=unknown"));
    assert_eq!(store.snapshot().last.fields.visible, Some(false));
    opening(
        Some(store.clone()),
        23,
        |_| false,
        || panic!("dispatch rejected"),
    );
    assert!(take()[1].contains("outcome=unavailable"));
    c
}

#[cfg(target_os = "linux")]
fn check_window_state(store: &Arc<Storage>, c: u64, take: &impl Fn() -> Vec<String>) {
    use gtk::gdk::WindowState;
    let mask = WindowState::ICONIFIED.bits();
    for bits in [mask, 0] {
        store.signal(
            c,
            "gtk",
            "window-state-event",
            Fields::default(),
            Some((mask, bits)),
        );
        let flags = take();
        assert_eq!(flags.len(), 1, "one window state edge");
        let line = &flags[0];
        assert!(line.contains("source=gtk event=window-state-event"));
        assert!(line.contains(&format!("changed={mask} state={bits} ")));
        assert!(line.contains(&format!("minimized={}", bits != 0)));
        assert!(line.contains("iconifiedChanged=true"));
    }
    let target = store.clone();
    opening(
        Some(store.clone()),
        24,
        |job| {
            job();
            true
        },
        move || {
            target.record(
                c,
                Observation {
                    event: "destroy",
                    source: "gtk",
                    ..Default::default()
                },
            );
            Some(Fields::default())
        },
    );
    store.record(c, observed("show", true));
    let final_lines = take();
    assert_eq!(final_lines.len(), 3);
    assert!(final_lines[1].contains("status=destroyed"));
    assert!(final_lines[2].contains("outcome=stale"));
    assert!(store.snapshot().destroyed());
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires an authorized Wayland session and a dedicated GTK test process"]
fn gtk_lifecycle_and_propagation() {
    use gtk::gio::prelude::ApplicationExt;
    gtk::init().unwrap();
    let app = gtk::Application::new(None, gtk::gio::ApplicationFlags::NON_UNIQUE);
    app.register(None::<&gtk::gio::Cancellable>).unwrap();
    let widget = gtk::ApplicationWindow::new(&app);
    let store = Arc::new(Storage::default());
    let generation = store.begin();
    bind(&widget, &store, generation);
    assert_eq!(store.snapshot().last.event, "seed");
    let propagated = std::rc::Rc::new(std::cell::Cell::new(false));
    let received = propagated.clone();
    widget.connect_event(move |_, _| {
        received.set(true);
        gtk::glib::Propagation::Proceed
    });
    let received = propagated.clone();
    widget.connect_window_state_event(move |_, _| {
        received.set(true);
        gtk::glib::Propagation::Proceed
    });
    let after_map = Arc::new(Mutex::new(Vec::new()));
    let after_unmap = after_map.clone();
    let on_map = store.clone();
    let on_unmap = store.clone();
    let mapped = after_map.clone();
    widget.connect_map(move |_| mapped.lock().unwrap().push(on_map.snapshot().last));
    widget.connect_unmap(move |_| after_unmap.lock().unwrap().push(on_unmap.snapshot().last));
    for _ in 0..2 {
        widget.show();
        assert!(widget.is_mapped());
        use gtk::gdk::{Event, EventType, WindowState};
        use gtk::glib::translate::ToGlibPtrMut;
        for (kind, name) in [(EventType::Map, "map"), (EventType::Unmap, "unmap")] {
            let event = Event::new(kind);
            let _ = widget.emit_by_name::<bool>("event", &[&event]);
            assert!(propagated.replace(false));
            let last = store.snapshot().last;
            assert_eq!((last.source, last.event), ("gdk", name));
        }
        let mask = WindowState::ICONIFIED.bits();
        for bits in [mask, 0] {
            let mut event = Event::new(EventType::WindowState);
            // SAFETY: this fresh, exclusively owned GdkEvent has the WindowState tag.
            unsafe {
                let ptr: *mut gtk::gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
                (*ptr).window_state.changed_mask = mask;
                (*ptr).window_state.new_window_state = bits;
            }
            for (signal, source) in [("event", "gdk"), ("window-state-event", "gtk")] {
                let _ = widget.emit_by_name::<bool>(signal, &[&event]);
                assert!(propagated.replace(false), "{signal} must propagate");
                let last = store.snapshot().last;
                assert_eq!((last.source, last.event), (source, "window-state-event"));
                assert_eq!(last.flags, Some((mask, bits)));
                assert_eq!(last.fields.minimized, Some(bits != 0));
            }
        }
        widget.hide();
        let last = store.snapshot().last;
        assert_eq!(last.event, "hide");
        assert_eq!(last.fields.visible, Some(false));
        assert_eq!(last.fields.mapped, Some(false));
    }
    let transitions = after_map.lock().unwrap();
    assert_eq!(transitions.len(), 4);
    for (edge, mapped) in transitions.iter().zip([true, false, true, false]) {
        assert_eq!(edge.source, "gtk");
        assert_eq!(edge.event, if mapped { "map" } else { "unmap" });
        assert_eq!(edge.fields.mapped, Some(mapped));
    }
    drop(transitions);
    widget.unrealize();
    assert_eq!(store.snapshot().last.event, "unrealize");
    widget.close();
}

#[test]
fn renderer_dispatch_records_only_canonical_events_without_invokes() {
    use tauri::Emitter;

    let observer = crate::loops::ipc_observer::IpcObserver::new();
    let tracked = observer.clone();
    let app = tauri::test::mock_builder()
        .invoke_handler(move |invoke| {
            tracked.note_invoke(invoke.message.command());
            true
        })
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let before = observer.last_invoke_snapshot();
    let (tx, rx) = std::sync::mpsc::channel();
    listen_with(&app, move |line| tx.send(line).unwrap());
    let dispatch = |payload: String| {
        app.emit_str("main-window-diagnostic", payload).unwrap();
        rx.try_iter().collect::<Vec<_>>()
    };
    for (caller, action) in [
        ("Titlebar", "minimize"),
        ("Titlebar", "maximize"),
        ("Titlebar", "unmaximize"),
        ("Titlebar", "close"),
        ("WindowErrorBoundary", "destroy"),
        ("WindowAPI.focusMain", "show"),
        ("WindowAPI.ensureTerminal", "show"),
    ] {
        let payload = serde_json::json!({
            "label":"main", "atMs":1, "caller":caller, "action":action
        });
        let line = format!("[main-call] label=main atMs=1 caller={caller} action={action}");
        assert_eq!(
            dispatch(payload.to_string()),
            [format!("{line} source=renderer")]
        );
    }
    for action in ["pagehide", "visibilitychange"] {
        for state in ["visible", "hidden"] {
            let payload = serde_json::json!({
                "label":"main", "atMs":9007199254740991_u64, "caller":"MainPage",
                "action":action, "state":state
            });
            let line = "[main-page] label=main atMs=9007199254740991 caller=MainPage";
            let expected = format!("{line} action={action} state={state} source=renderer");
            assert_eq!(dispatch(payload.to_string()), [expected]);
        }
    }
    for (caller, action, state) in [
        ("Other", "close", None),
        ("Other", "destroy", None),
        ("WindowErrorBoundary", "close", None),
        ("WindowErrorBoundary", "destroy", Some("visible")),
        ("WindowAPI.focusMain", "close", None),
        ("WindowAPI.ensureTerminal", "show", Some("hidden")),
        ("Other", "pagehide", Some("visible")),
        ("Other", "visibilitychange", Some("hidden")),
        ("MainPage", "close", Some("visible")),
        ("MainPage", "close", Some("hidden")),
        ("MainPage", "pagehide", Some("frozen")),
        ("MainPage", "visibilitychange", Some("frozen")),
    ] {
        let mut payload = serde_json::json!({
            "label":"main", "atMs":1, "caller":caller, "action":action
        });
        if let Some(state) = state {
            payload["state"] = state.into();
        }
        assert!(dispatch(payload.to_string()).is_empty(), "{payload}");
    }
    let valid = r#"{"label":"main","atMs":1,"caller":"Titlebar","action":"close"}"#;
    let padded = format!("{valid:512}");
    assert_eq!(dispatch(padded.clone()).len(), 1);
    for payload in [
        format!("{padded} "),
        valid.replace("main", "secondary"),
        valid.replace("close", "show"),
        valid.replace("close", "close\\nforged"),
        valid
            .replace("Titlebar", "MainPage")
            .replace("close", "pagehide"),
        valid.replace('}', r#","state":null}"#),
        valid.replace('}', r#","state":"hidden"}"#),
        valid.replace('}', r#","url":"private"}"#),
        valid.replace('}', r#","atMs":2}"#),
        valid.replace('1', "0"),
        valid.replace('1', "-1"),
        valid.replace('1', "1.5"),
        valid.replace('1', "9007199254740992"),
        valid.replace('1', r#""1""#),
        r#"["main",1,"Titlebar","close"]"#.into(),
        "{".into(),
    ] {
        assert!(dispatch(payload.clone()).is_empty(), "{payload}");
    }
    assert_eq!(observer.last_invoke_snapshot(), before);
}
