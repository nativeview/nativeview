//! Policy resolution and capability fallback.

use super::*;

#[test]
fn adaptive_policy_resolves_per_platform_and_toolkit() {
    let base = TraitEnvironment::default();

    let env = base
        .with::<PlatformOs>(PlatformOs::Ios)
        .with::<HostToolkit>(HostToolkit::UiKit);
    assert_eq!(
        PresentationPolicy::ADAPTIVE.resolve_in(&env),
        PresentationMode::Native
    );

    let env = base
        .with::<PlatformOs>(PlatformOs::MacOs)
        .with::<HostToolkit>(HostToolkit::AppKit);
    assert_eq!(
        PresentationPolicy::ADAPTIVE.resolve_in(&env),
        PresentationMode::Native
    );

    for (os, tk) in [
        (PlatformOs::Android, HostToolkit::AndroidCompose),
        (PlatformOs::Windows, HostToolkit::WinUiFabric),
        (PlatformOs::Linux, HostToolkit::Gtk),
    ] {
        let env = base.with::<PlatformOs>(os).with::<HostToolkit>(tk);
        assert_eq!(
            PresentationPolicy::ADAPTIVE.resolve_in(&env),
            PresentationMode::Native,
            "expected Native for {os:?}/{tk:?}"
        );
    }

    // Skia desktop on macOS matches the later `.on_skia(Custom)` rule.
    let env = env.with::<HostToolkit>(HostToolkit::Skia);
    assert_eq!(
        PresentationPolicy::ADAPTIVE.resolve_in(&env),
        PresentationMode::Custom
    );

    let env = base
        .with::<PlatformOs>(PlatformOs::Web)
        .with::<HostToolkit>(HostToolkit::WebDom);
    assert_eq!(
        PresentationPolicy::ADAPTIVE.resolve_in(&env),
        PresentationMode::Custom
    );
    // The DOM decides, not the OS: a web backend in a native process (SSR, tests) stays drawn.
    let env = env.with::<PlatformOs>(PlatformOs::MacOs);
    assert_eq!(
        PresentationPolicy::ADAPTIVE.resolve_in(&env),
        PresentationMode::Custom
    );

    // Default headless environment (PlatformOs::Unknown + HostToolkit::Headless) stays Custom.
    assert_eq!(
        PresentationPolicy::default(),
        PresentationPolicy::ADAPTIVE
    );
    assert_eq!(
        PresentationPolicy::ADAPTIVE.resolve_in(&base),
        PresentationMode::Custom
    );
}

#[test]
fn media_query_rules_use_last_match_wins() {
    let policy = PresentationPolicy::custom()
        .on_ios(PresentationMode::Native)
        .on_compact(PresentationMode::NativePopup);

    let env = TraitEnvironment::default()
        .with::<PlatformOs>(PlatformOs::Ios)
        .with::<SizeClass>(SizeClass::Expanded);
    assert_eq!(policy.resolve_in(&env), PresentationMode::Native);

    let env = env.with::<SizeClass>(SizeClass::Compact);
    assert_eq!(policy.resolve_in(&env), PresentationMode::NativePopup);
}

#[test]
fn capabilities_fallback_degrades_cleanly() {
    assert_eq!(
        PresentationMode::Native.with_capabilities(PresentationCaps::ALL),
        PresentationMode::Native
    );
    assert_eq!(
        PresentationMode::Native.with_capabilities(PresentationCaps {
            native_leaf: false,
            native_popup: true,
        }),
        PresentationMode::NativePopup
    );
    assert_eq!(
        PresentationMode::Native.with_capabilities(PresentationCaps::CUSTOM_ONLY),
        PresentationMode::Custom
    );
    assert_eq!(
        PresentationMode::NativePopup.with_capabilities(PresentationCaps::CUSTOM_ONLY),
        PresentationMode::Custom
    );
}
