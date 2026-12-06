//! Direct-FFI ops of the web leaf's [`WebSystemEnv`] (the shared in-memory backend off `wasm32`).
//! The browser host itself is tested by `tests/host.test.mjs` (`web_host_js_behavior`).

use std::sync::Arc;

use nativeview_abi::SurfaceToken;
use nativeview_system_env::spec::SystemEnvBackend as GeneratedSystemEnvBackend;
use nativeview_system_env::{parse_locale_tag, DirectSystemEnvClient, ThemeSnapshot};
use nativeview_system_env_web::{web_system_env_host_ops, WebSystemEnv};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn web_system_env_direct_get_theme_is_zero_alloc_and_tracks_updates() {
    let (_, probe) = count_allocs(|| std::hint::black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let theme = ThemeSnapshot { scale_factor_x100: 200, font_scale_x1000: 1500, ..ThemeSnapshot::default() };
    let locale = parse_locale_tag("de-DE", Some("Europe/Berlin".to_owned()), true);
    let env = Arc::new(WebSystemEnv::with_initial(theme, locale.clone()));
    let ops = web_system_env_host_ops(Arc::clone(&env));
    let direct = DirectSystemEnvClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("valid host ops");

    direct.get_theme().unwrap(); // first lock of the backend mutex may lazily allocate (macOS)
    let (raw, allocs) = count_allocs(|| direct.get_theme().unwrap());
    assert_eq!(allocs, 0, "steady-state DirectSystemEnvClient::get_theme must do zero heap allocs");
    assert_eq!(ThemeSnapshot::from(raw), theme);
    assert_eq!(direct.get_locale().unwrap(), locale);

    let dark = ThemeSnapshot { color_scheme: Some(nativeview_abi::ColorScheme::Dark), ..theme };
    env.set_theme(dark);
    assert_eq!(ThemeSnapshot::from(direct.get_theme().unwrap()), dark);
}
