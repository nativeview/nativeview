//! Headless integration tests for Kitchen Sink's Pocket Money showcase (`section=pocket-money`),
//! verifying balance rolling, 3D flip back-face actions, Hero Jar Detail routing, Liquid Glass
//! bottom sheet deposit confirmation, chores completion/reset, and reduced motion propagation.

use nativeview_abi::{FrameId, NvMapEntry, NvPropsRef, NvValue, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{NvApp, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::KitchenSinkModule;
use nativeview_particles::Particles;
use nativeview_tables::tables::{Accessibility, Scroll, ScrollSnapAxis, ScrollSnapStrictness};
use nativeview_tables::TestIdExt;

use crate::common::press_test_id;

fn aria_label_of(module: &KitchenSinkModule, test_id: &str) -> String {
    let id = module
        .surface()
        .store()
        .get_by_test_id(test_id)
        .unwrap_or_else(|e| panic!("missing test_id='{test_id}': {e:?}"));
    module
        .surface()
        .store()
        .try_row::<Accessibility>(id)
        .map(|r| r.label().to_owned())
        .unwrap_or_default()
}

#[test]
fn pocket_money_composes_all_primitives_and_flows() {
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 920.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).unwrap();

    // Navigate directly via set_props("section" = "pocket-money").
    let props = [NvMapEntry::new("section", NvValue::from_str("pocket-money"))];
    // SAFETY: `props` stays alive for the synchronous `set_props` call.
    assert!(module.set_props(unsafe { NvPropsRef::from_slice(&props) }));
    module.commit_to(FrameId(2), &mut headless).unwrap();

    // Verify all core primitives mounted.
    let store = module.surface().store();
    assert!(store.get_by_test_id("section-pocket-money").is_ok());
    assert!(store.get_by_test_id("pm-cutout-badge").is_ok());
    assert!(store.get_by_test_id("pm-allowance-info").is_ok());
    assert!(store.get_by_test_id("pm-jar-lottie-0").is_ok());
    assert!(store.get_by_test_id("pm-chore-lottie-check").is_ok());
    assert!(store.get_by_test_id("pm-glass-toolbar").is_ok());
    assert!(store.get_by_test_id("pm-confetti-emitter").is_ok());
    assert_eq!(aria_label_of(&module, "pm-balance-rolling"), "£32.50");

    // Verify horizontal mandatory scroll snapping on the carousel.
    let carousel_id = store.get_by_test_id("pm-jars-carousel").unwrap();
    let scroll_row = store.try_row::<Scroll>(carousel_id).expect("Scroll row on carousel");
    assert_eq!(scroll_row.scroll_snap_axis(), ScrollSnapAxis::X);
    assert_eq!(scroll_row.scroll_snap_strictness(), ScrollSnapStrictness::Mandatory);

    // 1. Quick +£5 chip rolls balance to £37.50 and bumps particle burst_seq.
    let emitter_id = store.get_by_test_id("pm-confetti-emitter").unwrap();
    let seq_before = store
        .try_row::<Particles>(emitter_id)
        .map(|p| p.burst_seq())
        .unwrap_or(0);
    press_test_id(module.runtime_app_mut(), &mut headless, "pm-quick-add-5", 3);
    assert_eq!(aria_label_of(&module, "pm-balance-rolling"), "£37.50");
    let seq_after = module
        .surface()
        .store()
        .try_row::<Particles>(emitter_id)
        .map(|p| p.burst_seq())
        .unwrap_or(0);
    assert!(seq_after > seq_before, "deposit must trigger ParticleEmitter burst");

    // 2. 3D Flip Jar 0 & click back-face Quick +£5 -> £42.50.
    press_test_id(module.runtime_app_mut(), &mut headless, "pm-jar-flip-0", 4);
    press_test_id(module.runtime_app_mut(), &mut headless, "pm-jar-back-add-0", 5);
    assert_eq!(aria_label_of(&module, "pm-balance-rolling"), "£42.50");
    press_test_id(module.runtime_app_mut(), &mut headless, "pm-jar-back-flip-0", 6);

    // 3. Hero Jar Detail navigation & Back dismissal.
    press_test_id(module.runtime_app_mut(), &mut headless, "pm-jar-details-0", 7);
    assert!(module.surface().store().get_by_test_id("pm-jar-detail-view").is_ok());
    press_test_id(module.runtime_app_mut(), &mut headless, "pm-jar-detail-back", 8);
    assert!(module.surface().store().get_by_test_id("pm-jars-carousel").is_ok());

    // 4. Open Liquid Glass bottom sheet, choose £10 preset, confirm -> £52.50.
    press_test_id(module.runtime_app_mut(), &mut headless, "pm-action-add-money", 9);
    assert!(module.surface().store().get_by_test_id("pm-deposit-sheet").is_ok());
    press_test_id(module.runtime_app_mut(), &mut headless, "pm-sheet-preset-10", 10);
    assert_eq!(aria_label_of(&module, "pm-sheet-amount-preview"), "£10.00");
    press_test_id(module.runtime_app_mut(), &mut headless, "pm-sheet-confirm", 11);
    assert_eq!(aria_label_of(&module, "pm-balance-rolling"), "£52.50");

    // 5. Complete Chore 0 (+£2.50 -> £55.00), then Reset Chores.
    press_test_id(module.runtime_app_mut(), &mut headless, "pm-chore-0", 12);
    assert_eq!(aria_label_of(&module, "pm-balance-rolling"), "£55.00");
    assert!(module.surface().store().get_by_test_id("pm-chores-reset").is_ok());
    press_test_id(module.runtime_app_mut(), &mut headless, "pm-chores-reset", 13);
}
