use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Accessibility, Interaction, TextContent, register_core_tables};
use nativeview_time_picker::{TIME_NONE, TimePickerValue, pack_time};

use super::*;

#[test]
fn time_picker_web_ssr_emits_native_input_bounds_step_seconds_and_css_layers() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (basic, with_secs, disabled_node, composite) = {
        let mut tx = store.tx();
        let basic = tx.create();
        let with_secs = tx.create();
        let disabled_node = tx.create();
        let composite = tx.create();
        let child = tx.create();
        tx.set_children(NodeId::ROOT, &[basic, with_secs, disabled_node, composite]);

        TimePickerValue {
            value: pack_time(14, 30, 0).unwrap(),
            min: pack_time(9, 0, 0).unwrap(),
            max: pack_time(17, 0, 0).unwrap(),
            step_seconds: 0,
            use_24h: true,
            disabled: false,
            placeholder: "HH:MM".to_owned(),
            label: "Meeting".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, basic);

        TimePickerValue {
            value: pack_time(8, 5, 30).unwrap(),
            min: pack_time(8, 0, 0).unwrap(),
            max: pack_time(12, 0, 0).unwrap(),
            step_seconds: 15,
            use_24h: false,
            disabled: false,
            placeholder: String::new(),
            label: "Precise".to_owned(),
            tint: None,
        }
        .write(&mut tx, with_secs);

        TimePickerValue {
            value: TIME_NONE,
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: false,
            disabled: true,
            placeholder: String::new(),
            label: "Locked".to_owned(),
            tint: None,
        }
        .write(&mut tx, disabled_node);

        TimePickerValue {
            value: pack_time(10, 0, 0).unwrap(),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: true,
            disabled: false,
            placeholder: String::new(),
            label: "Composite".to_owned(),
            tint: None,
        }
        .write(&mut tx, composite);
        tx.edit::<TextContent>(child).text("Custom");
        tx.set_children(composite, &[child]);

        tx.commit_into(&mut changes);
        (basic, with_secs, disabled_node, composite)
    };

    let mut web = WebBackend::new();
    let sys = TimePickerWebSystem::new();
    web.register_table_system(sys.clone());
    web.commit(&store, &changes).expect("commit");
    assert_eq!(sys.active_input_count(), 3);
    assert_eq!(sys.committed_value(basic).as_deref(), Some("14:30"));
    assert_eq!(sys.committed_value(with_secs).as_deref(), Some("08:05:30"));
    assert_eq!(sys.committed_value(disabled_node).as_deref(), Some(""));
    assert_eq!(sys.committed_value(composite), None);

    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains("class=\"nv nv-time-picker"), "{}", ssr.html);
    assert!(ssr.html.contains("type=\"time\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-time-picker=\"true\""), "{}", ssr.html);
    assert!(
        ssr.html.contains("value=\"14:30\" min=\"09:00\" max=\"17:00\" step=\"60\""),
        "{}",
        ssr.html
    );
    assert!(
        ssr.html.contains("value=\"08:05:30\" min=\"08:00:00\" max=\"12:00:00\" step=\"15\""),
        "{}",
        ssr.html
    );
    assert!(ssr.html.contains("data-nv-time-picker-disabled=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("role=\"group\""), "composite keeps group role: {}", ssr.html);
    assert!(ssr.style_css.contains("--nv-time-picker-tint:"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains(TIME_PICKER_BASE_CLASS), "{}", ssr.style_css);
    assert!(ssr.style_css.contains(TIME_PICKER_DISABLED_CLASS), "{}", ssr.style_css);
}

#[test]
fn time_picker_web_parse_change_and_a11y_override() {
    assert_eq!(parse_dom_time_change("", 32_400, 61_200), Some(TIME_NONE));
    assert_eq!(parse_dom_time_change_with_validity("", true, 32_400, 61_200), None);
    assert_eq!(parse_dom_time_change_with_validity("", false, 32_400, 61_200), Some(TIME_NONE));
    assert_eq!(parse_dom_time_change_with_validity("10:15", true, 32_400, 61_200), None);
    assert_eq!(parse_dom_time_change("10:15", 32_400, 61_200), Some(36_900));
    assert_eq!(parse_dom_time_change("07:00", 32_400, 61_200), Some(32_400));
    assert_eq!(parse_dom_time_change("22:00:00", 32_400, 61_200), Some(61_200));
    assert_eq!(parse_dom_time_change("99:99", 32_400, 61_200), None);

    assert!(should_snap_time_input(false, false, false));
    assert!(!should_snap_time_input(false, false, true));
    assert!(!should_snap_time_input(true, false, false));
    assert!(!should_snap_time_input(true, false, true));
    assert!(should_snap_time_input(true, true, false));
    assert!(should_snap_time_input(true, true, true));

    register_core_tables();
    let mut store = NodeStore::new();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        TimePickerValue {
            value: 0,
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: true,
            disabled: false,
            placeholder: String::new(),
            label: "Fallback".to_owned(),
            tint: None,
        }
        .write(&mut tx, n);
        tx.edit::<Accessibility>(n).label("Explicit");
        tx.edit::<Interaction>(n).disabled(true);
        tx.commit_into(&mut ChangeSet::default());
        n
    };
    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains("aria-label=\"Explicit\""), "{}", ssr.html);
    assert!(!ssr.html.contains("Fallback"), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-time-picker-disabled=\"true\""), "{}", ssr.html);
    assert!(should_sync_retagged_time_picker(&store, n, "input"));
    assert!(!should_sync_retagged_time_picker(&store, n, "div"));
}
