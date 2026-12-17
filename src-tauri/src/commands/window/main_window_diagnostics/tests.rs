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
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("main_window_diagnostics::tests::episode_evidence")
            .env("AC_5995_NATIVE_CHILD", "1")
            .status()
            .unwrap();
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
    assert!(take()[0].contains("ageMs=1000 generation=1"));
    let b = store.begin();
    let pending = store.snapshot();
    assert_eq!(pending.last.fields.visible, None);
    assert!(pending.sampled.is_none());
    let guard = store.last.lock().unwrap();
    assert_eq!(store.snapshot().generation, b);
    assert!(store.snapshot().sampled.is_none());
    drop(guard);
    silence(app.handle(), at + 1);
    assert!(take()[1].contains("ageMs=unknown generation=2 status=unknown"));
    let mut jobs = Vec::new();
    sample(
        Some(store.clone()),
        21,
        b,
        |job| {
            jobs.push(job);
            true
        },
        || panic!("late read"),
    );
    let c = store.begin();
    store.record(b, observed("seed", true));
    assert!(store.snapshot().sampled.is_none());
    store.unavailable(c);
    store.record(c, observed("seed", false));
    sample(
        Some(store.clone()),
        22,
        c,
        |job| {
            jobs.push(job);
            true
        },
        || Some(observed("show", true).fields),
    );
    assert_eq!(take().len(), 3);
    jobs.pop().unwrap()();
    jobs.pop().unwrap()();
    let samples = take();
    assert_eq!(samples.len(), 2);
    assert!(samples[0].contains("episodeAtMs=22 generation=3"));
    assert!(samples[0].contains("outcome=observed visible=true"));
    assert!(samples[1].contains("episodeAtMs=21 generation=2"));
    assert!(samples[1].contains("outcome=stale visible=unknown"));
    assert_eq!(store.snapshot().last.fields.visible, Some(false));
    sample(
        Some(store.clone()),
        23,
        c,
        |_| false,
        || panic!("dispatch rejected"),
    );
    assert!(take()[0].contains("outcome=unavailable"));
    let target = store.clone();
    sample(
        Some(store.clone()),
        24,
        c,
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
    assert_eq!(final_lines.len(), 2);
    assert!(final_lines[0].contains("status=destroyed"));
    assert!(final_lines[1].contains("outcome=stale"));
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
    widget.connect_event(move |_, event| {
        if event.event_type() == gtk::gdk::EventType::Map {
            received.set(true);
        }
        gtk::glib::Propagation::Proceed
    });
    for _ in 0..2 {
        widget.show();
        assert!(widget.is_mapped());
        let event = gtk::gdk::Event::new(gtk::gdk::EventType::Map);
        let _ = widget.emit_by_name::<bool>("event", &[&event]);
        assert!(propagated.replace(false));
        assert_eq!(store.snapshot().last.event, "map");
        widget.hide();
        let last = store.snapshot().last;
        assert_eq!(last.event, "hide");
        assert_eq!(last.fields.visible, Some(false));
        assert_eq!(last.fields.mapped, Some(false));
    }
    widget.unrealize();
    assert_eq!(store.snapshot().last.event, "unrealize");
    widget.close();
}
