use super::*;

#[test]
fn debian_1366_by_768_keeps_the_title_bar_and_panel_visible() {
    let monitor = Size::new(1366.0, 768.0);
    let work = Size::new(1366.0, 720.0);
    for area in [
        work_area::available(Some(monitor), Some(work)),
        work_area::available(Some(monitor), None),
    ] {
        for saved in [
            Preference::default(),
            Preference::normal(Size::new(2500.0, 1600.0)),
        ] {
            let (size, minimum) = saved.fit(area);
            assert_eq!(size.width, saved.size().width.min(1297.0));
            assert_eq!(size.height, 680.0);
            assert!(size.height + 40.0 <= work.height);
            assert_eq!(minimum, MINIMUM);
        }
    }
}

#[test]
fn respects_logical_work_area_and_relaxes_the_minimum_on_tiny_displays() {
    let saved = Preference::default();
    let monitor = Size::new(960.0, 540.0);
    let spanning_work_area = Size::new(1920.0, 510.0);
    let (size, minimum) = saved.fit(work_area::available(
        Some(monitor),
        Some(spanning_work_area),
    ));
    assert_eq!(size, Size::new(912.0, 470.0));
    assert_eq!(minimum, MINIMUM.min(size));
    assert_eq!(saved.fit(None), (MINIMUM, MINIMUM));
    assert_eq!(
        saved.fit(Some(Size::new(1920.0, 1040.0))),
        (PREFERRED, MINIMUM)
    );
}

#[test]
fn stale_replies_and_maximizing_cannot_replace_the_normal_size() {
    let id = window::Id::unique();
    let mut state = State::default();
    let _ = state.open(None);
    let _ = state.update(Event::Measured(id, Some(Size::new(1800.0, 1000.0))));
    let normal = Preference::normal(Size::new(1110.0, 702.0));
    let _ = state.update(Event::Resized(id, normal.size()));
    let _ = state.update(Event::Observed(1, Some(normal)));
    let zoomed = Preference {
        width: 1800,
        height: 1000,
        maximized: true,
    };
    let _ = state.update(Event::Resized(id, zoomed.size()));
    let _ = state.update(Event::Observed(2, Some(zoomed)));
    let _ = state.update(Event::Observed(1, Some(Preference::default())));
    let _ = state.update(Event::Observed(2, None));
    assert!(state.preference.maximized);
    assert_eq!(state.preference.size(), normal.size());
    assert_eq!(state.preference.observed(Some(normal)), normal);
}

#[test]
fn compact_overrides_the_saved_size_and_keeps_narrow_sidebar_behavior() {
    let (mut app, _) = crate::app::App::new();
    let compact = restore(&["--compact".into()]);
    assert_eq!(compact, Some(Preference::normal(MINIMUM)));
    assert!(restore(&["--example".into()]).is_none());
    assert!(restore(&["--screenshot".into()]).is_none());
    let id = window::Id::unique();
    app.selection.wide = true;
    app.selection.sidebar = true;
    let _ = app.window_event(Event::Resized(id, MINIMUM));
    assert!(app.selection.sidebar);
    let _ = app.window_event(Event::Measured(id, Some(Size::new(1400.0, 920.0))));
    assert!(app.selection.wide && app.selection.sidebar);
    let _ = app.window_event(Event::Resized(id, MINIMUM));
    assert!(!app.selection.wide && !app.selection.sidebar);
}

#[test]
fn window_settings_are_independent_and_malformed_data_is_ignored() {
    let root = tempfile::tempdir().unwrap();
    let desktop = jacket_desktop::Desktop::with_directories(
        root.path().join("data"),
        root.path().join("cache"),
        root.path().join("resources"),
        root.path().join("home"),
    )
    .unwrap();
    let saved = Preference {
        width: 888,
        height: 676,
        maximized: true,
    };
    crate::app::persistence::write_preferences(&desktop, FILE, &saved).unwrap();
    assert_eq!(read(desktop.data_root()), Some(saved));
    assert!(!desktop.data_root().join("native-preferences.json").exists());
    std::fs::write(desktop.data_root().join(FILE), "invalid").unwrap();
    assert_eq!(read(desktop.data_root()), None);
}

#[test]
fn ignores_invalid_saved_dimensions() {
    let mut state = State::default();
    let _ = state.open(Some(Preference {
        width: 0,
        height: 10,
        maximized: true,
    }));
    assert_eq!(state.preference, Preference::default());
}
