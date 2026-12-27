use nativeview_host_services::TypedEventBus;
use nativeview_system_env::{ColorScheme, SystemEnvBridge, ThemeSnapshot, match_media};
use nativeview_tables::media::MediaEnv;
use std::sync::{Arc, Mutex};

#[test]
fn retained_theme_and_viewport_changes_emit_only_transitions_until_drop() {
    let bus = TypedEventBus::new();
    let mut theme = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        ..Default::default()
    };
    SystemEnvBridge::publish_theme_snapshot(&bus, theme);
    let events = Arc::new(Mutex::new(Vec::new()));
    let output = events.clone();
    let query = match_media(
        "screen and (prefers-color-scheme: DARK) and (min-width: 720px), (prefers-reduced-motion: reduce)",
    );
    bus.publish_retained_notify(MediaEnv {
        width_pt: 600.,
        ..Default::default()
    });
    let watch = query.subscribe(&bus, move |v| output.lock().unwrap().push(v));
    bus.publish_retained_notify(MediaEnv {
        width_pt: 720.,
        ..Default::default()
    });
    bus.publish_retained_notify(MediaEnv {
        width_pt: 800.,
        ..Default::default()
    });
    theme.color_scheme = Some(ColorScheme::Light);
    SystemEnvBridge::publish_theme_snapshot(&bus, theme);
    theme.reduced_motion = true;
    SystemEnvBridge::publish_theme_snapshot(&bus, theme);
    drop(watch);
    assert_eq!(bus.subscriber_count::<ThemeSnapshot>(), 0);
    assert_eq!(bus.subscriber_count::<MediaEnv>(), 0);
    assert_eq!(*events.lock().unwrap(), [false, true, false, true]);
}

#[test]
fn parses_preferences_dimensions_negation_and_resolution_without_assuming_unknown_features() {
    let env = MediaEnv {
        width_pt: 700.,
        height_pt: 400.,
        coarse_pointer: true,
        ..Default::default()
    };
    let theme = ThemeSnapshot {
        reduced_transparency: true,
        scale_factor_x100: 200,
        ..Default::default()
    };
    for q in [
        "not print",
        "(orientation: landscape)",
        "(pointer: coarse)",
        "(prefers-reduced-transparency: reduce)",
        "(resolution: 192dpi)",
        "(min-resolution: 2dppx)",
        "(max-height: 400px)",
    ] {
        assert!(match_media(q).matches(&env, &theme), "{q}");
    }
    for q in [
        "not",
        "(pointer: unknown)",
        "not (unknown: yes)",
        "(min-width: NaNpx)",
        "(max-height: 399px)",
        "(resolution: 1dppx)",
        "(prefers-reduced-motion: reduce)",
    ] {
        assert!(!match_media(q).matches(&env, &theme), "{q}");
    }
}

#[test]
fn boolean_terms_css_whitespace_and_fractional_viewports_match_engine_rules() {
    let env = MediaEnv {
        width_pt: 599.75,
        height_pt: 400.25,
        forced_colors: true,
        ..Default::default()
    };
    let theme = ThemeSnapshot {
        reduced_motion: true,
        ..Default::default()
    };
    for query in [
        "only\tscreen\n and   (pointer)",
        "not\rprint",
        "((prefers-reduced-motion) and (forced-colors))",
        "(max-width:599px) and (max-height:400px)",
    ] {
        assert!(match_media(query).matches(&env, &theme), "{query}");
    }
    assert!(!match_media("(max-width:598px)").matches(&env, &theme));
    assert!(!match_media("(prefers-reduced-transparency)").matches(&env, &theme));
}

#[test]
fn callbacks_are_serial_even_when_the_initial_callback_publishes() {
    let bus = Arc::new(TypedEventBus::new());
    let signal = Arc::clone(&bus);
    let events = Arc::new(Mutex::new(Vec::new()));
    let output = events.clone();
    let _guard = match_media("(prefers-reduced-motion)").subscribe(&bus, move |v| {
        if !v {
            SystemEnvBridge::publish_theme_snapshot(
                &signal,
                ThemeSnapshot {
                    reduced_motion: true,
                    ..Default::default()
                },
            );
        }
        output.lock().unwrap().push(v);
    });
    assert_eq!(*events.lock().unwrap(), [false, true]);
}

#[test]
fn competing_publishers_never_enter_a_callback_concurrently() {
    let bus = TypedEventBus::new();
    let entered = Arc::new(std::sync::Barrier::new(2));
    let resume = Arc::new(std::sync::Barrier::new(2));
    let events = Arc::new(Mutex::new(Vec::new()));
    let output = events.clone();
    let gate = entered.clone();
    let paused = resume.clone();
    let _guard = match_media("(forced-colors)").subscribe(&bus, move |v| {
        if v {
            gate.wait();
            paused.wait();
        }
        output.lock().unwrap().push(v);
    });
    std::thread::scope(|scope| {
        scope.spawn(|| {
            bus.publish_retained_notify(MediaEnv {
                forced_colors: true,
                ..Default::default()
            })
        });
        entered.wait();
        bus.publish_retained_notify(MediaEnv::default());
        resume.wait();
    });
    assert_eq!(*events.lock().unwrap(), [false, true, false]);
}
