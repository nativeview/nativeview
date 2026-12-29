//! Browser settings and app-specific state through the same sessions the shell mounts.

use nativeview_abi::{
    BrowserViewportAlignment, ColorScheme, DeviceTier, FrameId, NvMapEntry, NvPropsRef, NvValue,
    SurfaceId,
};
use nativeview_backend_web::WebBackend;
use nativeview_engine::Viewport;
use nativeview_interop::traits::{
    ContainerSize, HighContrast, HostToolkit, Printing, ReactiveTraitStore, ReducedMotion, TraitKey,
};
use nativeview_tables::TestIdExt;

use crate::{WebAppDescriptor, WebAppSession};

const PHONE: Viewport = Viewport {
    width: 390.0,
    height: 844.0,
    scale_factor: 2.0,
};
const DESKTOP: Viewport = Viewport {
    width: 1280.0,
    height: 800.0,
    scale_factor: 1.0,
};
const ALIGNMENT: BrowserViewportAlignment = BrowserViewportAlignment {
    screen_width: 390.0,
    screen_height: 844.0,
    top_inset: Some(47.0),
    visible_bottom: Some(720.0),
    ..BrowserViewportAlignment::NONE
};

fn traits(session: &WebAppSession) -> &ReactiveTraitStore {
    session
        .app()
        .reactive_runtime()
        .expect("reactive module")
        .traits()
}

fn check_setting<K: TraitKey>(
    session: &mut WebAppSession,
    store: &ReactiveTraitStore,
    seed: fn(&mut WebAppSession, K::Value) -> bool,
    value: K::Value,
) where
    K::Value: Copy + std::fmt::Debug,
{
    let name = std::any::type_name::<K>();
    let changed = store.peek::<K>() != value;
    assert_eq!(seed(session, value), changed, "{name} dirty flag");
    assert_eq!(store.peek::<K>(), value, "{name} did not reach the runtime");
    let revision = store.revision::<K>();
    assert!(!seed(session, value), "repeated {name} dirtied the app");
    assert_eq!(
        store.revision::<K>(),
        revision,
        "repeated {name} notified observers"
    );
}

fn check_settings(descriptor: WebAppDescriptor) {
    let mut session = descriptor.build_session(SurfaceId::ROOT, WebBackend::new(), DESKTOP);
    let store = traits(&session).clone();
    assert_eq!(store.peek::<HostToolkit>(), HostToolkit::WebDom);
    assert_eq!(store.peek::<ContainerSize>().width, DESKTOP.width);
    session.replace_backend_with_viewport(WebBackend::new(), PHONE);
    assert_eq!(store.peek::<ContainerSize>().width, PHONE.width);

    for enabled in [true, false, true] {
        let frame = session.frame_id();
        let scheme = if enabled {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };
        let tier = if enabled {
            DeviceTier::Constrained
        } else {
            DeviceTier::High
        };
        let alignment = if enabled {
            ALIGNMENT
        } else {
            BrowserViewportAlignment::NONE
        };
        check_setting::<ColorScheme>(
            &mut session,
            &store,
            WebAppSession::seed_color_scheme,
            scheme,
        );
        check_setting::<ReducedMotion>(
            &mut session,
            &store,
            WebAppSession::seed_reduced_motion,
            enabled,
        );
        check_setting::<HighContrast>(
            &mut session,
            &store,
            WebAppSession::seed_high_contrast,
            enabled,
        );
        check_setting::<Printing>(&mut session, &store, WebAppSession::seed_printing, enabled);
        check_setting::<DeviceTier>(&mut session, &store, WebAppSession::seed_device_tier, tier);
        check_setting::<BrowserViewportAlignment>(
            &mut session,
            &store,
            WebAppSession::seed_browser_viewport_alignment,
            alignment,
        );
        assert_eq!(
            session.frame_id(),
            frame,
            "seeding should not commit a frame"
        );
        if frame == FrameId::ZERO {
            session.render_initial().expect("mount after seeding");
        } else {
            session
                .render_and_submit()
                .expect("commit updated settings");
        }
        let live = traits(&session);
        assert_eq!(live.peek::<ColorScheme>(), scheme);
        assert_eq!(live.peek::<ReducedMotion>(), enabled);
        assert_eq!(live.peek::<HighContrast>(), enabled);
        assert_eq!(live.peek::<Printing>(), enabled);
        assert_eq!(live.peek::<DeviceTier>(), tier);
        assert_eq!(live.peek::<BrowserViewportAlignment>(), alignment);
    }

    session.resize_viewport(DESKTOP).expect("desktop resize");
    assert!(store.peek::<HighContrast>());
    assert!(store.peek::<ReducedMotion>());
    assert_eq!(store.peek::<ContainerSize>().width, DESKTOP.width);
    assert_eq!(store.peek::<ContainerSize>().height, DESKTOP.height);
    assert!(
        session
            .set_color_scheme(ColorScheme::Light)
            .expect("light")
            .is_some()
    );
    assert!(
        session
            .set_color_scheme(ColorScheme::Light)
            .expect("unchanged light")
            .is_none()
    );
    assert!(
        session
            .set_device_tier(DeviceTier::Standard)
            .expect("standard")
            .is_some()
    );
    assert!(
        session
            .set_device_tier(DeviceTier::Standard)
            .expect("unchanged tier")
            .is_none()
    );
}

fn check_restore(desc: WebAppDescriptor, key: &str, value: &str, target: &str) {
    let mut session = desc.build_session(SurfaceId::ROOT, WebBackend::new(), DESKTOP);
    let entries = [NvMapEntry::new(key, NvValue::from_str(value))];
    // SAFETY: the string slices and entry remain live during this synchronous props call.
    assert!(session.set_props(unsafe { NvPropsRef::from_slice(&entries) }));
    session.render_initial().expect("mount deep link");
    assert!(session.store().find_by_test_id(target).is_some());
    let state = session.snapshot_state().expect("module snapshot");
    assert_eq!(
        session.snapshot_all_state().as_deref(),
        Some(state.as_slice())
    );
    assert!(!session.try_restore_state(&[]));
    assert!(!session.try_restore_state(&state[..state.len() / 2]));
    assert!(session.store().find_by_test_id(target).is_some());

    let mount = |app: &mut WebAppSession| {
        assert_eq!(app.app_slug(), Some(desc.slug));
        assert_eq!(app.schema_version(), desc.schema_version);
        let _ = app.seed_color_scheme(ColorScheme::Light);
        assert!(app.seed_browser_viewport_alignment(ALIGNMENT));
        app.render_initial().expect("restored frame");
        assert_eq!(traits(app).peek::<ColorScheme>(), ColorScheme::Light);
        assert_eq!(traits(app).peek::<BrowserViewportAlignment>(), ALIGNMENT);
        app.store()
            .get_by_test_id(target)
            .expect("restored selection")
    };
    let canonical = session
        .app()
        .build_canonical_for_state(SurfaceId::ROOT, DESKTOP, &state)
        .expect("canonical restore");
    let mut canonical =
        WebAppSession::with_app(SurfaceId::ROOT, canonical, WebBackend::new(), DESKTOP);
    let canonical_id = mount(&mut canonical);

    // Per-instance HTML control IDs can differ. Exercise positional hydration with
    // the actual canonical output and check the stable node and stylesheet identities.
    #[cfg(all(feature = "ssr", not(target_arch = "wasm32")))]
    let backend = WebBackend::hydrate_from_ssr(&canonical.render_ssr());
    #[cfg(any(not(feature = "ssr"), target_arch = "wasm32"))]
    let backend = WebBackend::new();
    let (mut restored, ok) =
        (desc.build_session_with_state)(SurfaceId::ROOT, backend, DESKTOP, Some(&state));
    assert!(ok);
    assert_eq!(mount(&mut restored), canonical_id);
    #[cfg(all(feature = "ssr", not(target_arch = "wasm32")))]
    {
        let report = restored.backend().hydration_report();
        assert!(
            report.hydrated && report.adopted_nodes > 0 && report.is_clean(),
            "{report:?}"
        );
        let client = restored.render_ssr();
        assert_eq!(report.expected_root_hash, Some(client.root_hash));
        assert_eq!(canonical.render_ssr().rule_hashes, client.rule_hashes);
    }
}

#[cfg(feature = "app-kitchen-sink")]
#[test]
fn kitchen_sink_system_settings() {
    check_settings(super::kitchen_sink::descriptor());
}

#[cfg(feature = "app-studio")]
#[test]
fn studio_system_settings() {
    check_settings(super::studio::descriptor());
}

#[cfg(feature = "app-kitchen-sink")]
#[test]
fn kitchen_sink_snapshots_keep_the_selected_demo() {
    check_restore(
        super::kitchen_sink::descriptor(),
        "demo",
        "forms",
        "section-forms",
    );
}

#[cfg(feature = "app-studio")]
#[test]
fn studio_snapshots_keep_the_route() {
    check_restore(
        super::studio::descriptor(),
        "route",
        "/stream",
        "stream-viewport",
    );
}

#[cfg(feature = "app-studio")]
#[test]
fn studio_keeps_seeded_accessibility_on_mount() {
    use nativeview_engine::NvApp;
    use nativeview_interop::traits::{HighContrast, ReducedMotion};
    use nativeview_studio_workspace_app::StudioWorkspaceModule;

    let mut studio = StudioWorkspaceModule::create(SurfaceId::ROOT);
    assert!(studio.runtime_app().set_high_contrast(true));
    assert!(studio.runtime_app_mut().set_reduced_motion(true));
    let _ = studio.render(FrameId(1));
    assert!(studio.traits().peek::<HighContrast>());
    assert!(studio.traits().peek::<ReducedMotion>());
}
