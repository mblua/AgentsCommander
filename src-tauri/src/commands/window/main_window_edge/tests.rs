use super::*;

const SIZE: (f64, f64) = (1600.0, 1000.0);

fn at(x: f64) -> Option<EdgePoint> {
    edge_point((x, 400.0), SIZE)
}

#[test]
fn the_band_is_16_px_on_each_side() {
    for (x, edge) in [
        (0.0, true),
        (15.9, true),
        (16.0, false),
        (800.0, false),
        (1583.9, false),
        (1584.0, true),
        (1599.0, true),
    ] {
        assert_eq!(at(x).map(|point| point.edge), Some(edge), "x {x}");
    }
    let top = edge_point((800.0, 0.0), SIZE);
    assert_eq!(top.map(|point| point.edge), Some(false), "top side");
}

#[test]
fn the_page_gets_fractions_and_null() {
    let json = |point| serde_json::to_string::<Option<EdgePoint>>(&point).unwrap();
    assert_eq!(
        json(edge_point((1592.0, 250.0), SIZE)),
        r#"{"x":0.995,"y":0.25,"edge":true}"#
    );
    assert_eq!(json(None), "null");
}

#[test]
fn a_page_without_size_has_no_point() {
    for size in [(0.0, 1000.0), (1600.0, 0.0), (0.0, 0.0)] {
        assert_eq!(edge_point((0.0, 0.0), size), None, "{size:?}");
    }
}

#[test]
fn a_grab_or_a_child_widget_is_not_an_exit() {
    let outside = NotifyType::Ancestor;
    assert!(is_exit(CrossingMode::Normal, outside));
    assert!(is_exit(CrossingMode::Ungrab, outside));
    assert!(!is_exit(CrossingMode::Grab, outside));
    assert!(!is_exit(CrossingMode::GtkGrab, outside));
    assert!(!is_exit(CrossingMode::Normal, NotifyType::Inferior));
}

#[test]
fn a_finger_or_a_pen_is_not_a_mouse() {
    for source in [None, Some(InputSource::Mouse), Some(InputSource::Touchpad)] {
        assert!(is_mouse(source), "{source:?}");
    }
    for source in [
        InputSource::Touchscreen,
        InputSource::Pen,
        InputSource::Eraser,
    ] {
        assert!(!is_mouse(Some(source)), "{source:?}");
    }
}

#[test]
fn the_page_hears_the_side_the_exit_and_the_first_point_back() {
    let (edge, middle) = (at(1599.0), at(800.0));
    let follows = PageFollows::default();
    // [point, whether sending works, whether it must be sent]
    for (step, (point, works, expected)) in [
        (middle, true, false),
        (edge, true, true),
        (edge, true, true),
        (middle, true, true),
        (middle, true, false),
        (None, true, true),
        (middle, false, true),
        (middle, true, true),
        (middle, true, false),
    ]
    .into_iter()
    .enumerate()
    {
        let sent = Cell::new(None);
        follows.tell(point, |point| {
            sent.set(Some(point));
            works
        });
        assert_eq!(sent.get(), expected.then_some(point), "step {step}");
    }
}
