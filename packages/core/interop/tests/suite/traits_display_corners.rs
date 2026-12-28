//! `DisplayCornerRadii` built-in trait slot, sanitization, and `TraitEnvironment` sanitization
//! tests for `nativeview-interop`.

use nativeview_interop::traits::{
    decode_display_corners_payload, BuiltinTraitSlot, BuiltinTraits, DisplayCornerRadii,
    TextScale, TraitEnvironment, TraitOverrides, TraitStore,
};

#[test]
fn trait_environment_from_builtins_sanitizes_raw_text_scale() {
    for (raw, expected) in [
        (f32::NAN, 1.0),
        (f32::INFINITY, 1.0),
        (0.0, 1.0),
        (-2.5, 1.0),
        (0.2, 0.5),
        (2.25, 2.25),
        (9.0, 3.5),
    ] {
        let env = TraitEnvironment::from_builtins(BuiltinTraits {
            text_scale: raw,
            ..BuiltinTraits::default()
        });
        let got = env.get::<TextScale>();
        assert!(
            (got - expected).abs() < 1e-4,
            "from_builtins(text_scale={raw}) expected {expected}, got {got}"
        );
    }
}

#[test]
fn display_corner_radii_store_overrides_continuous_equality_and_sanitization() {
    let mut store = TraitStore::new();
    assert_eq!(store.get::<DisplayCornerRadii>(), DisplayCornerRadii::ZERO);
    assert_eq!(store.revision::<DisplayCornerRadii>(), 0);

    let iphone = DisplayCornerRadii::uniform(55.0, true);
    assert!(store.set::<DisplayCornerRadii>(iphone));
    assert_eq!(store.get::<DisplayCornerRadii>(), iphone);
    assert_eq!(store.revision::<DisplayCornerRadii>(), 1);
    assert!(!store.set::<DisplayCornerRadii>(iphone));
    assert_eq!(store.revision::<DisplayCornerRadii>(), 1);

    // Changing only `continuous` must be detected as a trait change.
    let circular = DisplayCornerRadii::uniform(55.0, false);
    assert!(store.set::<DisplayCornerRadii>(circular));
    assert_eq!(store.get::<DisplayCornerRadii>(), circular);
    assert_eq!(store.revision::<DisplayCornerRadii>(), 2);

    // Non-finite and negative radii sanitize to 0.0; repeated invalid writes are idempotent.
    let dirty = DisplayCornerRadii {
        top_left: f32::NAN,
        top_right: -12.0,
        bottom_right: f32::INFINITY,
        bottom_left: 24.0,
        continuous: 1,
    };
    assert!(store.set::<DisplayCornerRadii>(dirty));
    assert_eq!(
        store.get::<DisplayCornerRadii>(),
        DisplayCornerRadii::new(0.0, 0.0, 0.0, 24.0, true)
    );
    assert_eq!(store.revision::<DisplayCornerRadii>(), 3);
    assert!(!store.set::<DisplayCornerRadii>(dirty));
    assert_eq!(store.revision::<DisplayCornerRadii>(), 3);

    // TraitOverrides + TraitEnvironment equality honors `continuous` differences.
    let ov_cont = TraitOverrides::single::<DisplayCornerRadii>(iphone);
    let ov_circ = TraitOverrides::single::<DisplayCornerRadii>(circular);
    assert_ne!(ov_cont, ov_circ);
    let env_cont = TraitEnvironment::new().with_overrides(&ov_cont);
    let env_circ = TraitEnvironment::new().with_overrides(&ov_circ);
    assert_ne!(env_cont, env_circ);
    assert_eq!(env_cont.get::<DisplayCornerRadii>(), iphone);
    assert_eq!(env_circ.get::<DisplayCornerRadii>(), circular);

    let (changed, _) = store.apply_overrides(&ov_cont);
    assert_ne!(changed & BuiltinTraitSlot::DisplayCornerRadii.bit(), 0);
    assert_eq!(store.get::<DisplayCornerRadii>(), iphone);

    // Wire payload decoder validates exact 20-byte length and continuous <= 1.
    let raw_ok = iphone.to_le_bytes();
    assert_eq!(decode_display_corners_payload(&raw_ok), Some(iphone));
    assert_eq!(decode_display_corners_payload(&raw_ok[..16]), None);
    let mut bad_cont = raw_ok;
    bad_cont[16..20].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(decode_display_corners_payload(&bad_cont), None);
}
