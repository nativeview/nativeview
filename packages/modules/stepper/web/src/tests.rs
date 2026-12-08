use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_stepper::StepperValue;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Interaction, TextContent, register_core_tables};

use super::*;

#[test]
fn stepper_web_ssr_emits_group_two_buttons_boundary_disabled_and_css_layers() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (at_min, at_max_wraps, disabled_all, composite) = {
        let mut tx = store.tx();
        let at_min = tx.create();
        let at_max_wraps = tx.create();
        let disabled_all = tx.create();
        let composite = tx.create();
        let child = tx.create();
        tx.set_children(NodeId::ROOT, &[at_min, at_max_wraps, disabled_all, composite]);

        StepperValue {
            value: 0.0,
            min: 0.0,
            max: 10.0,
            step: 1.0,
            wraps: false,
            disabled: false,
            label: "At min".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, at_min);
        tx.edit::<Interaction>(at_min).focusable(true);

        StepperValue {
            value: 10.0,
            min: 0.0,
            max: 10.0,
            step: 1.0,
            wraps: true,
            disabled: false,
            label: "Wraps".to_owned(),
            tint: None,
        }
        .write(&mut tx, at_max_wraps);

        StepperValue {
            value: 5.0,
            min: 0.0,
            max: 10.0,
            step: 1.0,
            wraps: false,
            disabled: true,
            label: "Disabled".to_owned(),
            tint: None,
        }
        .write(&mut tx, disabled_all);

        StepperValue {
            value: 3.0,
            min: 0.0,
            max: 10.0,
            step: 1.0,
            wraps: false,
            disabled: false,
            label: "Composite".to_owned(),
            tint: None,
        }
        .write(&mut tx, composite);
        tx.edit::<TextContent>(child).text("Custom");
        tx.set_children(composite, &[child]);

        tx.commit_into(&mut changes);
        (at_min, at_max_wraps, disabled_all, composite)
    };

    let mut web = WebBackend::new();
    let sys = StepperWebSystem::new();
    web.register_table_system(sys.clone());
    web.commit(&store, &changes).expect("commit");
    assert_eq!(sys.active_control_count(), 3);
    assert_eq!(sys.committed_value(at_min), Some(0.0));
    assert_eq!(sys.committed_value(at_max_wraps), Some(10.0));
    assert_eq!(sys.committed_value(disabled_all), Some(5.0));
    assert_eq!(sys.committed_value(composite), None);

    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains("class=\"nv nv-stepper"), "{}", ssr.html);
    assert!(ssr.html.contains("role=\"group\""), "{}", ssr.html);
    assert!(
        ssr.html.contains("data-nv-stepper-op=\"dec\" aria-label=\"Decrement\" disabled>−"),
        "at min without wraps disables decrement button: {}",
        ssr.html
    );
    assert!(
        ssr.html.contains("data-nv-stepper-op=\"inc\" aria-label=\"Increment\">+"),
        "increment remains enabled at min: {}",
        ssr.html
    );
    assert!(ssr.html.contains("data-nv-stepper-disabled=\"true\""), "{}", ssr.html);
    assert!(
        ssr.style_css.contains("@supports (color:light-dark(white,black))"),
        "{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css
            .contains(".nv-stepper:not([data-nv-stepper-disabled=\"true\"])>button[data-nv-stepper-op]:disabled{opacity:0.4;}"),
        "must avoid double-dimming when whole stepper is disabled: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(":focus-visible{outline:2px solid"),
        "must preserve focus-visible outline: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("@media (forced-colors:active){.nv-stepper>button[data-nv-stepper-op]:disabled{opacity:1!important;color:GrayText;}}"),
        "must style disabled stepper buttons for forced-colors: {}",
        ssr.style_css
    );
    assert!(ssr.style_css.contains("--nv-stepper-tint:"), "{}", ssr.style_css);

    // Transitioning standalone -> composite removes committed state cleanly.
    let mut tx2 = store.tx();
    let extra = tx2.create();
    tx2.edit::<TextContent>(extra).text("Now composite");
    tx2.set_children(at_min, &[extra]);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("retag commit");
    assert_eq!(sys.active_control_count(), 2);
    assert_eq!(sys.committed_value(at_min), None);
}
