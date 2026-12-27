//! Interactive `/demos` catalog and `/demos/<slug>` studio stage backed by `nativeview-demos`.
//!
//! Each demo's live view and studio page live in per-demo lazy WASM split chunks registering only
//! the browser table systems and Direct-FFI hosts that specific demo requires.

mod card;
mod catalog_page;
mod stage_page;
mod studio_panels;
#[cfg(all(test, not(target_arch = "wasm32"), feature = "web"))]
mod tests;

use nativeview_view::{AnyView, LazyView, MountCx, define_split_view};

pub use catalog_page::DemosCatalogPage;
pub use stage_page::DemoStagePage;

#[cfg(all(target_arch = "wasm32", feature = "web"))]
fn register_web_haptics_direct_ops() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    static REGISTERED_GEN: AtomicU32 = AtomicU32::new(0);

    if let Some(env) = nativeview_app::use_direct_host().peek_env()
        && let Some(state) = nativeview_backend_web_runtime::WebDirectState::from_env(env)
    {
        let surface_gen = state.surface().reload_gen;
        if REGISTERED_GEN.swap(surface_gen, Ordering::AcqRel) != surface_gen {
            let haptics = Arc::new(nativeview_haptics_web::WebHaptics::default());
            state.register_op(Box::new(nativeview_haptics::box_haptics_host_ops(haptics)));
        }
    }
}

/// Registers lazy web systems required by static `/demos` gallery previews (`shader` for
/// `shader-field` / `tactile-controls` / `mobile-craft` and `glass` for `fluid-sheet` /
/// `shader-field` / `mobile-craft`). Kept inside the `docs_demos` split chunk so Frame-0 `/`
/// remains slim.
pub(crate) fn setup_demos_catalog_web(cx: &mut MountCx<'_>) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        nativeview_backend_web::register_lazy_web_systems(cx, "web:demos_catalog", |reg| {
            reg.register(nativeview_shader_web::ShaderWebSystem::new())
                .register(nativeview_glass_web::GlassWebSystem::new());
        });
    }
    let _ = cx;
}

/// Registers lazy web systems required by `flight-search` (`motion` and `text-input` are already
/// mounted on the Frame-0 shell).
pub(crate) fn setup_flight_search_web(cx: &mut MountCx<'_>) {
    let _ = cx;
}

/// Registers lazy web systems required by `fluid-sheet` (`gestures`, `glass`, `haptics`).
pub(crate) fn setup_fluid_sheet_web(cx: &mut MountCx<'_>) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        nativeview_backend_web::register_lazy_web_systems(cx, "web:demo_fluid_sheet", |reg| {
            reg.register(nativeview_gestures_web::WebGestureSystem::new())
                .register(nativeview_glass_web::GlassWebSystem::new())
                .register(nativeview_haptics_web::HapticWebSystem::new());
        });
        register_web_haptics_direct_ops();
    }
    let _ = cx;
}

/// Registers lazy web systems required by `shared-deck` (`gestures`, `haptics`).
pub(crate) fn setup_shared_deck_web(cx: &mut MountCx<'_>) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        nativeview_backend_web::register_lazy_web_systems(cx, "web:demo_shared_deck", |reg| {
            reg.register(nativeview_gestures_web::WebGestureSystem::new())
                .register(nativeview_haptics_web::HapticWebSystem::new());
        });
        register_web_haptics_direct_ops();
    }
    let _ = cx;
}

/// Registers lazy web systems required by `tactile-dial` (`gestures`, `haptics`).
pub(crate) fn setup_tactile_dial_web(cx: &mut MountCx<'_>) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        nativeview_backend_web::register_lazy_web_systems(cx, "web:demo_tactile_dial", |reg| {
            reg.register(nativeview_gestures_web::WebGestureSystem::new())
                .register(nativeview_haptics_web::HapticWebSystem::new());
        });
        register_web_haptics_direct_ops();
    }
    let _ = cx;
}

/// Registers lazy web systems required by `shader-field` (`shader`, `glass`, `gestures`, `haptics`).
pub(crate) fn setup_shader_field_web(cx: &mut MountCx<'_>) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        nativeview_backend_web::register_lazy_web_systems(cx, "web:demo_shader_field", |reg| {
            reg.register(nativeview_shader_web::ShaderWebSystem::new())
                .register(nativeview_glass_web::GlassWebSystem::new())
                .register(nativeview_gestures_web::WebGestureSystem::new())
                .register(nativeview_haptics_web::HapticWebSystem::new());
        });
        register_web_haptics_direct_ops();
    }
    let _ = cx;
}

/// Registers lazy web systems required by `rolling-otp` (`haptics`; `motion`, `text-input`, and
/// `svg` are already mounted on the Frame-0 shell).
pub(crate) fn setup_rolling_otp_web(cx: &mut MountCx<'_>) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        nativeview_backend_web::register_lazy_web_systems(cx, "web:demo_rolling_otp", |reg| {
            reg.register(nativeview_haptics_web::HapticWebSystem::new());
        });
        register_web_haptics_direct_ops();
    }
    let _ = cx;
}

/// Registers lazy web systems required by `tactile-controls` (`shader`, `gestures`, `haptics`;
/// `motion` is already mounted on the Frame-0 shell).
pub(crate) fn setup_tactile_controls_web(cx: &mut MountCx<'_>) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        nativeview_backend_web::register_lazy_web_systems(cx, "web:demo_tactile_controls", |reg| {
            reg.register(nativeview_shader_web::ShaderWebSystem::new())
                .register(nativeview_gestures_web::WebGestureSystem::new())
                .register(nativeview_haptics_web::HapticWebSystem::new());
        });
        register_web_haptics_direct_ops();
    }
    let _ = cx;
}

/// Registers lazy web systems required by `motion-catalog` (`haptics`; `motion` and `svg` are
/// already mounted on the Frame-0 shell).
pub(crate) fn setup_motion_catalog_web(cx: &mut MountCx<'_>) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        nativeview_backend_web::register_lazy_web_systems(cx, "web:demo_motion_catalog", |reg| {
            reg.register(nativeview_haptics_web::HapticWebSystem::new());
        });
        register_web_haptics_direct_ops();
    }
    let _ = cx;
}

/// Registers lazy web systems required by `like-burst` (`gestures`, `haptics`; `motion` and `svg`
/// are already mounted on the Frame-0 shell).
pub(crate) fn setup_like_burst_web(cx: &mut MountCx<'_>) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        nativeview_backend_web::register_lazy_web_systems(cx, "web:demo_like_burst", |reg| {
            reg.register(nativeview_gestures_web::WebGestureSystem::new())
                .register(nativeview_haptics_web::HapticWebSystem::new());
        });
        register_web_haptics_direct_ops();
    }
    let _ = cx;
}

/// Registers lazy web systems required by `mobile-craft` (`shader`, `glass`, `haptics`; `motion`,
/// `text-input`, and `svg` are already mounted on the Frame-0 shell).
pub(crate) fn setup_mobile_craft_web(cx: &mut MountCx<'_>) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        nativeview_backend_web::register_lazy_web_systems(cx, "web:demo_mobile_craft", |reg| {
            reg.register(nativeview_shader_web::ShaderWebSystem::new())
                .register(nativeview_glass_web::GlassWebSystem::new())
                .register(nativeview_haptics_web::HapticWebSystem::new());
        });
        register_web_haptics_direct_ops();
    }
    let _ = cx;
}

define_split_view!(
    demo_live_flight_search_split,
    "demo_live_flight_search",
    || nativeview_demos::build_demo_live("flight-search").unwrap_or_else(AnyView::empty),
    setup: |cx| {
        setup_flight_search_web(cx);
    }
);

define_split_view!(
    demo_live_fluid_sheet_split,
    "demo_live_fluid_sheet",
    || nativeview_demos::build_demo_live("fluid-sheet").unwrap_or_else(AnyView::empty),
    setup: |cx| {
        setup_fluid_sheet_web(cx);
    }
);

define_split_view!(
    demo_live_shared_deck_split,
    "demo_live_shared_deck",
    || nativeview_demos::build_demo_live("shared-deck").unwrap_or_else(AnyView::empty),
    setup: |cx| {
        setup_shared_deck_web(cx);
    }
);

define_split_view!(
    demo_live_tactile_dial_split,
    "demo_live_tactile_dial",
    || nativeview_demos::build_demo_live("tactile-dial").unwrap_or_else(AnyView::empty),
    setup: |cx| {
        setup_tactile_dial_web(cx);
    }
);

define_split_view!(
    demo_live_shader_field_split,
    "demo_live_shader_field",
    || nativeview_demos::build_demo_live("shader-field").unwrap_or_else(AnyView::empty),
    setup: |cx| {
        setup_shader_field_web(cx);
    }
);

define_split_view!(
    demo_live_rolling_otp_split,
    "demo_live_rolling_otp",
    || nativeview_demos::build_demo_live("rolling-otp").unwrap_or_else(AnyView::empty),
    setup: |cx| {
        setup_rolling_otp_web(cx);
    }
);

define_split_view!(
    demo_live_tactile_controls_split,
    "demo_live_tactile_controls",
    || nativeview_demos::build_demo_live("tactile-controls").unwrap_or_else(AnyView::empty),
    setup: |cx| {
        setup_tactile_controls_web(cx);
    }
);

define_split_view!(
    demo_live_motion_catalog_split,
    "demo_live_motion_catalog",
    || nativeview_demos::build_demo_live("motion-catalog").unwrap_or_else(AnyView::empty),
    setup: |cx| {
        setup_motion_catalog_web(cx);
    }
);

define_split_view!(
    demo_live_like_burst_split,
    "demo_live_like_burst",
    || nativeview_demos::build_demo_live("like-burst").unwrap_or_else(AnyView::empty),
    setup: |cx| {
        setup_like_burst_web(cx);
    }
);

define_split_view!(
    demo_live_mobile_craft_split,
    "demo_live_mobile_craft",
    || nativeview_demos::build_demo_live("mobile-craft").unwrap_or_else(AnyView::empty),
    setup: |cx| {
        setup_mobile_craft_web(cx);
    }
);

/// Builds a lazily code-split live demo view for `slug`, falling back to its static preview while
/// the WASM split chunk loads on browser targets.
#[must_use]
pub fn lazy_live_demo_view(slug: &'static str) -> AnyView {
    let chunk = match slug {
        "flight-search" => demo_live_flight_search_split(),
        "fluid-sheet" => demo_live_fluid_sheet_split(),
        "shared-deck" => demo_live_shared_deck_split(),
        "tactile-dial" => demo_live_tactile_dial_split(),
        "shader-field" => demo_live_shader_field_split(),
        "rolling-otp" => demo_live_rolling_otp_split(),
        "tactile-controls" => demo_live_tactile_controls_split(),
        "motion-catalog" => demo_live_motion_catalog_split(),
        "like-burst" => demo_live_like_burst_split(),
        "mobile-craft" => demo_live_mobile_craft_split(),
        _ => return AnyView::empty(),
    };
    AnyView::new(LazyView::from_split(chunk).fallback(move || {
        nativeview_demos::build_demo_preview(slug).unwrap_or_else(AnyView::empty)
    }))
}
