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

#[cfg(feature = "app-kitchen-sink")]
#[test]
fn kitchen_sink_paints_host_polarity_contrast_and_keeps_user_choice() {
    use nativeview_tables::tables::{ColorSchemeHint, Typography, Visual};

    let mut session = super::kitchen_sink::descriptor().build_session(
        SurfaceId::ROOT,
        WebBackend::new(),
        DESKTOP,
    );
    let colors = |s: &WebAppSession, expected: ColorSchemeHint| {
        let store = s.store();
        let visual = store.row::<Visual>(store.get_by_test_id("kitchen-sink-root").expect("root"));
        assert_eq!(visual.color_scheme(), expected);
        let title = store.get_by_test_id("ks-brand-title").expect("title");
        (visual.background(), store.row::<Typography>(title).color())
    };
    let _ = session.seed_color_scheme(ColorScheme::Light);
    session.render_initial().expect("first frame");
    let light = colors(&session, ColorSchemeHint::Light);
    assert!(light.0.r() > light.1.r());
    assert!(
        session
            .set_color_scheme(ColorScheme::Dark)
            .expect("dark")
            .is_some()
    );
    let dark = colors(&session, ColorSchemeHint::Dark);
    assert!(dark.0.r() < dark.1.r());
    session
        .set_color_scheme(ColorScheme::Light)
        .expect("return to light");
    assert_eq!(light, colors(&session, ColorSchemeHint::Light));
    assert!(session.seed_high_contrast(true));
    session.render_and_submit().expect("high contrast");
    assert_ne!(light.1, colors(&session, ColorSchemeHint::Light).1);
    let pin = |session: &mut WebAppSession, value: &str| {
        let entries = [NvMapEntry::new("theme", NvValue::from_str(value))];
        // SAFETY: the string and its entry are live throughout synchronous prop delivery.
        assert!(session.set_props(unsafe { NvPropsRef::from_slice(&entries) }));
        session.render_and_submit().expect("apply preference");
    };
    pin(&mut session, "dark");
    colors(&session, ColorSchemeHint::Dark);
    session.seed_high_contrast(false);
    session.render_and_submit().expect("contrast while pinned");
    assert_eq!(dark, colors(&session, ColorSchemeHint::Dark));
    pin(&mut session, "auto");
    assert_eq!(light, colors(&session, ColorSchemeHint::Light));
}

#[cfg(feature = "app-kitchen-sink")]
#[test]
fn kitchen_sink_native_appearance_updates_the_runtime() {
    use nativeview_abi::ContrastLevel;
    use nativeview_engine::NvApp;
    use nativeview_example_kitchen_sink_app::KitchenSinkModule;
    use nativeview_system_env::ThemeSnapshot;

    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    assert_eq!(
        module.runtime_app().traits().peek::<ColorScheme>(),
        ColorScheme::Dark
    );
    assert!(module.set_color_scheme(ColorScheme::Light));
    assert_eq!(
        module.runtime_app().traits().peek::<ColorScheme>(),
        ColorScheme::Light
    );
    let theme = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        contrast: ContrastLevel::High,
        reduced_motion: true,
        ..Default::default()
    };
    assert!(module.apply_os_theme(theme));
    assert!(!module.apply_os_theme(theme));
    let store = module.runtime_app().traits();
    assert_eq!(store.peek::<ColorScheme>(), ColorScheme::Dark);
    assert!(store.peek::<HighContrast>() && store.peek::<ReducedMotion>());
}

#[cfg(feature = "app-studio")]
mod studio_env {
    use super::*;
    use nativeview_engine::NvApp;
    use nativeview_interop::traits::{Locale, ScaleFactor, TextScale};
    use nativeview_studio_workspace_app::StudioWorkspaceModule;
    use nativeview_system_env::{EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID, ThemeSnapshot};

    fn session() -> WebAppSession {
        super::super::studio::descriptor().build_session(
            SurfaceId::ROOT,
            WebBackend::new(),
            DESKTOP,
        )
    }

    #[test]
    fn repeated_direct_theme_reasserts_a_pin_after_a_media_query_change() {
        let mut s = session();
        s.render_initial().expect("mount");
        for scheme in [ColorScheme::Light, ColorScheme::Dark] {
            let theme = ThemeSnapshot {
                color_scheme: Some(scheme),
                ..Default::default()
            };
            let deliver = |s: &mut WebAppSession| {
                s.dispatch_direct_event(
                    NV_MOD_SYSTEM_ENV_SERVICE_ID,
                    EVENT_THEME_CHANGED,
                    nativeview_abi::NV_DIRECT_EVENT_FLAG_RETAINED,
                    &theme.to_repr_c_bytes(),
                )
                .expect("direct theme")
            };
            deliver(&mut s);
            let opposite = if scheme == ColorScheme::Light {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            };
            s.set_color_scheme(opposite).expect("OS changed");
            s.seed_high_contrast(true);
            s.seed_reduced_motion(true);
            assert!(deliver(&mut s).is_some());
            assert_eq!(traits(&s).peek::<ColorScheme>(), scheme);
            assert!(!traits(&s).peek::<HighContrast>());
            assert!(!traits(&s).peek::<ReducedMotion>());
            assert!(deliver(&mut s).is_none());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn browser_seeds_after_direct_binding_survive_mount() {
        use crate::{WebAppSessionExt, WebHostServices};
        use std::sync::Arc;
        let mut s = session();
        let host = WebHostServices::headless(
            Arc::new(nativeview_clipboard_web::WebClipboard::default()),
            Arc::new(nativeview_system_env_web::WebSystemEnv::with_initial(
                ThemeSnapshot::default(),
                Default::default(),
            )),
        );
        s.bind_web_host_services(host);
        s.seed_color_scheme(ColorScheme::Dark);
        s.seed_high_contrast(true);
        s.seed_reduced_motion(true);
        s.render_initial().expect("mount after binding");
        assert_eq!(traits(&s).peek::<ColorScheme>(), ColorScheme::Dark);
        assert!(traits(&s).peek::<HighContrast>() && traits(&s).peek::<ReducedMotion>());
    }

    #[test]
    fn light_preference_survives_live_snapshot_restore() {
        let mut s = session();
        s.render_initial().expect("mount");
        let bytes = s.snapshot_state().expect("snapshot");
        s.set_color_scheme(ColorScheme::Light).expect("light");
        assert!(s.try_restore_state(&bytes));
        s.render_and_submit().expect("remount");
        assert_eq!(traits(&s).peek::<ColorScheme>(), ColorScheme::Light);
    }

    #[test]
    fn native_light_preference_survives_mount() {
        let mut module = StudioWorkspaceModule::create(SurfaceId::ROOT);
        let _ = module.set_color_scheme(ColorScheme::Light);
        module.render(FrameId(1));
        assert_eq!(module.traits().peek::<ColorScheme>(), ColorScheme::Light);
    }

    #[test]
    fn retained_theme_is_not_replayed_over_newer_browser_inputs_on_restore() {
        let mut s = session();
        let dark = ThemeSnapshot {
            color_scheme: Some(ColorScheme::Dark),
            ..Default::default()
        };
        s.app_mut().dispatch_direct_event(
            NV_MOD_SYSTEM_ENV_SERVICE_ID,
            EVENT_THEME_CHANGED,
            nativeview_abi::NV_DIRECT_EVENT_FLAG_RETAINED,
            &dark.to_repr_c_bytes(),
        );
        s.seed_color_scheme(ColorScheme::Light);
        s.seed_reduced_motion(true);
        s.render_initial().expect("mount");
        assert_eq!(traits(&s).peek::<ColorScheme>(), ColorScheme::Light);
        let state = s.snapshot_state().expect("snapshot");
        assert!(s.try_restore_state(&state));
        s.render_and_submit().expect("remount");
        assert_eq!(traits(&s).peek::<ColorScheme>(), ColorScheme::Light);
        assert!(traits(&s).peek::<ReducedMotion>());
        assert!(
            s.dispatch_direct_event(
                NV_MOD_SYSTEM_ENV_SERVICE_ID,
                EVENT_THEME_CHANGED,
                0,
                &[1, 2]
            )
            .expect("ignore malformed theme")
            .is_none()
        );
        assert!(traits(&s).peek::<ReducedMotion>());
    }

    #[test]
    fn shell_scheme_pin_leaves_contrast_and_motion_independent() {
        use nativeview_abi::ContrastLevel;
        use std::{cell::Cell, rc::Rc};
        let mut s = session();
        let settings = Rc::new(Cell::new((Some(ColorScheme::Light), None)));
        s.app_mut().bind_appearance_override(Rc::clone(&settings));
        s.seed_color_scheme(ColorScheme::Dark);
        s.seed_high_contrast(true);
        s.seed_reduced_motion(true);
        s.render_initial().expect("pinned");
        assert_eq!(traits(&s).peek::<ColorScheme>(), ColorScheme::Light);
        assert!(traits(&s).peek::<HighContrast>() && traits(&s).peek::<ReducedMotion>());
        settings.set((None, Some(ContrastLevel::High)));
        assert!(s.seed_color_scheme(ColorScheme::Dark));
        assert!(!s.seed_high_contrast(false));
        settings.set((None, None));
        assert!(s.seed_high_contrast(false));
    }

    #[test]
    fn workspace_actions_leave_host_scale_and_locale_alone() {
        let mut s = session();
        s.render_initial().expect("mount");
        let app = s.app().reactive_runtime().expect("runtime");
        app.in_root_scope(|| {
            app.traits().set::<ScaleFactor>(2.5);
            app.traits().set::<TextScale>(1.75);
            app.traits().set::<Locale>(Locale::new("ja-JP"));
        });
        s.resize_viewport(PHONE).expect("resize");
        assert_eq!(traits(&s).peek::<ScaleFactor>(), 2.5);
        assert_eq!(traits(&s).peek::<TextScale>(), 1.75);
        assert_eq!(traits(&s).peek::<Locale>(), Locale::new("ja-JP"));
    }
}

#[test]
fn viewport_replay_goes_through_the_owner_on_first_commit() {
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_backend_web_runtime::{ReactiveWebApp, ReactiveWebOwner};
    use nativeview_engine::RuntimeApp;
    struct Owner(ReactiveRuntimeApp, nativeview_reactive::LocalSignal<u32>);
    impl ReactiveWebOwner for Owner {
        fn runtime(&self) -> &ReactiveRuntimeApp {
            &self.0
        }
        fn runtime_mut(&mut self) -> &mut ReactiveRuntimeApp {
            &mut self.0
        }
        fn input(&mut self, batch: nativeview_abi::ValidatedEvents<'_>) -> bool {
            let handled = self.0.dispatch_events(batch);
            if self.0.surface().is_mounted() && batch.iter().any(|e| e.is_viewport()) {
                self.0.in_root_scope(|| self.1.set(1));
                return true;
            }
            handled
        }
    }
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || ());
    let signal = app.in_root_scope(|| nativeview_reactive::LocalSignal::new(0));
    let owner = ReactiveWebApp::new(Owner(app, signal), |_| {});
    let mut session =
        WebAppSession::with_app(SurfaceId::ROOT, Box::new(owner), WebBackend::new(), DESKTOP);
    session.render_initial().expect("mount");
    assert_eq!(
        session
            .app()
            .reactive_runtime()
            .expect("app")
            .in_root_scope(|| signal.get()),
        1
    );
}

#[test]
fn host_theme_reaches_plain_reactive_apps_without_a_module() {
    use nativeview_abi::ContrastLevel;
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_system_env::ThemeSnapshot;
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || ());
    let mut s = WebAppSession::new_reactive(SurfaceId::ROOT, app, |_| {}, WebBackend::new(), DESKTOP);
    let settings = crate::appearance::HostThemeOverride::default();
    s.app_mut().bind_appearance_override(settings.clone());
    s.seed_color_scheme(ColorScheme::Light);
    s.render_initial().expect("mount");
    for (scheme, contrast, browser) in [
        (Some(ColorScheme::Dark), ContrastLevel::High, ColorScheme::Light),
        (Some(ColorScheme::Light), ContrastLevel::Standard, ColorScheme::Dark),
        (None, ContrastLevel::High, ColorScheme::Dark),
    ] {
        s.seed_color_scheme(browser);
        s.seed_high_contrast(browser == ColorScheme::Dark);
        let media = *s.backend().media_env();
        settings.set((scheme, Some(contrast)));
        let os = ThemeSnapshot { color_scheme: Some(browser), ..Default::default() };
        let merged = crate::appearance::resolve_theme(&settings, os);
        assert!(crate::appearance::stage_appearance(&mut s, merged));
        s.render_and_submit().expect("host theme");
        assert_eq!(*s.backend().media_env(), media);
        assert_eq!(traits(&s).peek::<ColorScheme>(), scheme.unwrap_or(browser));
        assert_eq!(traits(&s).peek::<HighContrast>(), contrast == ContrastLevel::High);
        assert!(!crate::appearance::stage_appearance(&mut s, merged));
    }
}

#[cfg(feature = "app-studio")]
#[test]
fn studio_theme_prop_releases_a_launch_pin_and_preserves_contrast() {
    use nativeview_abi::ContrastLevel;
    use nativeview_system_env::ThemeSnapshot;
    let app = super::studio::descriptor();
    let mut s = app.build_session(SurfaceId::ROOT, WebBackend::new(), DESKTOP);
    let settings = app.host_theme_prop(&[("theme".into(), "light".into())]).expect("shell theme");
    settings.set((settings.get().0, Some(ContrastLevel::High)));
    s.app_mut().bind_appearance_override(settings.clone());
    s.seed_color_scheme(ColorScheme::Dark);
    s.seed_high_contrast(false);
    s.render_initial().expect("pinned");
    let os = ThemeSnapshot { color_scheme: Some(ColorScheme::Dark), ..Default::default() };
    for (token, changed, pin) in [
        ("sepia", false, Some(ColorScheme::Light)),
        (" auto ", true, None),
        ("LIGHT", true, Some(ColorScheme::Light)),
        ("system", true, None),
        ("system", false, None),
    ] {
        assert_eq!(crate::appearance::set_theme_prop(&mut s, &settings, token, os), changed, "{token}");
        if changed {
            s.render_and_submit().expect("apply theme");
        }
        assert!(s.backend().media_env().dark_mode);
        assert_eq!(s.backend().media_env().contrast, nativeview_tables::media::MediaContrastPref::NoPreference);
        assert_eq!(settings.get(), (pin, Some(ContrastLevel::High)));
        assert_eq!(traits(&s).peek::<ColorScheme>(), pin.unwrap_or(ColorScheme::Dark));
        assert!(traits(&s).peek::<HighContrast>());
    }
    assert!(s.seed_color_scheme(ColorScheme::Light));
}
