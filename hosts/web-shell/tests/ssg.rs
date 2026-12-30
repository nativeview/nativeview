//! Validate the static shell and, for the Chrome suite, publish those exact pages.
#![cfg(all(feature = "ssr", not(target_arch = "wasm32")))]

use nativeview_abi::SurfaceId;
use nativeview_backend_web::{WebBackend, inject_ssg_into_shell_html};
use nativeview_engine::Viewport;

#[test]
fn registered_apps_have_a_static_first_frame() {
    let output = std::env::var_os("NV_WEB_SSG_DIR").map(std::path::PathBuf::from);
    let viewport = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 1.0,
    };
    for app in nativeview_web_shell::registered_apps() {
        let mut session = app.build_session(SurfaceId::ROOT, WebBackend::new(), viewport);
        session.render_initial().expect("render first frame");
        let page = inject_ssg_into_shell_html(
            include_str!("../index.html"),
            "app",
            app.slug,
            app.schema_version,
            &session.render_ssr(),
        );
        assert!(!page.contains("Loading the NV Web WASM bundle"));
        assert!(page.contains("data-nv-ssr-hash="));
        for marker in [
            "<style data-nv-base",
            "<style data-nv-ssr",
            "<script data-nv-snapshot-boot",
            "<script data-nv-replay",
        ] {
            assert_eq!(page.matches(marker).count(), 1, "{} {marker}", app.slug);
        }
        if let Some(dir) = &output {
            std::fs::write(dir.join(format!("{}.html", app.slug)), page).expect("stage SSG page");
        }
    }
}
