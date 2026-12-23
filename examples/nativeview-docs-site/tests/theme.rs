//! Theme contract of the official docs site on every host path: OS-following appearance (headless,
//! browser, native module), the user's mode shared with the host across rebuilds, appearance-correct
//! static SSR, and rendered text contrast on real pages in all four polarities.

use nativeview_tables::TestIdExt;
use nativeview_abi::{
    EventBatchBuf, FrameId, HostServiceId, NodeId, SurfaceId, TimestampUs,
    NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_docs::DocsViewport;
use nativeview_docs_site::ssr::{APPEARANCE_STYLE_ATTR, THEME_MODE_BOOT_SCRIPT, appearance_overrides, appearance_token};
use nativeview_docs_site::{
    DocsHost, DocsSiteModule, THEME_MODE_STORAGE_KEY, create_nv_docs_surface_full, embedded_compiled_site,
    render_docs_ssr,
};
use nativeview_engine::NvApp;
use nativeview_system_env::{
    ColorScheme, ContrastLevel, ThemeSnapshot, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_ui::audit::text_contrast_violations;
use nativeview_ui::{Appearance, ColorHex, Polarity, Skin, TenantBrand, Theme, ThemeMode};
use nativeview_view::ReactiveSurface;
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};

/// A `data-*` attribute of the rendered `docs-root` (what the user sees; hosts read the host).
fn rendered_root_attr(surface: &ReactiveSurface, key: &str) -> Option<String> {
    let store = surface.store();
    let id = surface.store().find_by_test_id("docs-root")?;
    let list = store.resource::<DataAttrList>(store.try_row::<HtmlDataAttrs>(id)?.entries())?;
    list.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_owned())
}

fn find(surface: &ReactiveSurface, test_id: &str) -> NodeId {
    surface.store().get_by_test_id(test_id).expect("exactly one node with this test_id")
}

struct Site {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    frame: u64,
}

impl Site {
    fn new(surface: ReactiveSurface) -> Self {
        let mut site = Self { surface, backend: HeadlessBackend::new(), frame: 0 };
        site.render();
        site
    }

    fn render(&mut self) {
        self.frame += 1;
        self.surface.commit_to(FrameId(self.frame), &mut self.backend).expect("headless commit_to");
    }

    fn theme_attr(&self) -> Option<String> {
        rendered_root_attr(&self.surface, "theme")
    }

    fn press(&mut self, test_id: &str) {
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            find(&self.surface, test_id),
            TimestampUs(self.frame * 16_000),
            8.0,
            8.0,
        );
        assert!(self.surface.dispatch_events(batch.as_validated()), "{test_id} press handled");
        self.render();
    }
}

fn os_theme(scheme: ColorScheme, contrast: ContrastLevel) -> ThemeSnapshot {
    ThemeSnapshot { color_scheme: Some(scheme), contrast, ..ThemeSnapshot::default() }
}

fn mount(host: &DocsHost, route: &str) -> Site {
    Site::new(host.mount(SurfaceId::ROOT, embedded_compiled_site(), route, "", DocsViewport::desktop_default()))
}

#[test]
fn headless_hosts_honor_default_dark_when_the_os_reports_no_scheme() {
    for (default_dark, attr) in [(true, "dark"), (false, "light")] {
        let site = Site::new(create_nv_docs_surface_full(
            SurfaceId::ROOT,
            embedded_compiled_site(),
            "/",
            "",
            DocsViewport::desktop_default(),
            default_dark,
        ));
        assert_eq!(site.theme_attr().as_deref(), Some(attr), "default_dark={default_dark}");
        assert_eq!(rendered_root_attr(&site.surface, "theme-mode").as_deref(), Some("system"));
    }
}

#[test]
fn live_os_changes_retheme_and_rebuilds_keep_the_user_mode() {
    let host = DocsHost::new(os_theme(ColorScheme::Light, ContrastLevel::Standard), ThemeMode::System, true);
    let mut site = mount(&host, "/");
    assert_eq!(site.theme_attr().as_deref(), Some("light"));

    host.publish_theme(os_theme(ColorScheme::Dark, ContrastLevel::Standard));
    site.render();
    assert_eq!(site.theme_attr().as_deref(), Some("dark"), "System mode follows the OS live");
    assert!(host.theme().is_dark());

    // The user pins Light via Workbench Appearance: the host reads it from the shared cell...
    site.press("docs-workbench-toggle");
    site.press("docs-theme-mode-option-light");
    assert_eq!(host.theme_mode(), ThemeMode::Light);
    assert!(!host.theme().is_dark(), "host chrome resolves the pinned mode");
    // ...and a host rebuild (browser popstate, native route prop) keeps it.
    let rebuilt = mount(&host, "/docs/guides/routing");
    assert_eq!(rendered_root_attr(&rebuilt.surface, "theme-mode").as_deref(), Some("light"));
    assert_eq!(rebuilt.theme_attr().as_deref(), Some("light"), "pinned mode beats the dark OS");
}

/// The native module re-themes on Direct-FFI `ThemeChanged` events (`NV_IFACE_DIRECT_HOST = 6`)
/// through `nativeview-system-env`, in place: no rebuild, same route, across all four appearances.
#[test]
fn native_module_follows_host_theme_events_without_rebuilding() {
    let host = DocsHost::new(os_theme(ColorScheme::Light, ContrastLevel::Standard), ThemeMode::System, true);
    let mut module = DocsSiteModule::with_host(SurfaceId::ROOT, host);
    let _ = module.render(FrameId(1));
    let root = find(module.surface(), "docs-root");
    for (frame, (scheme, contrast, polarity, attr)) in [
        (ColorScheme::Dark, ContrastLevel::Standard, Polarity::Dark, "dark"),
        (ColorScheme::Dark, ContrastLevel::High, Polarity::HighContrastDark, "dark"),
        (ColorScheme::Light, ContrastLevel::High, Polarity::HighContrastLight, "light"),
        (ColorScheme::Light, ContrastLevel::Standard, Polarity::Light, "light"),
    ]
    .into_iter()
    .enumerate()
    {
        let raw = os_theme(scheme, contrast).to_repr_c_bytes();
        assert!(
            module.dispatch_direct_event(
                NV_MOD_SYSTEM_ENV_SERVICE_ID,
                EVENT_THEME_CHANGED,
                NV_DIRECT_EVENT_FLAG_RETAINED,
                &raw,
            ),
            "{polarity:?} direct theme event accepted"
        );
        let _ = module.render(FrameId(frame as u64 + 2));
        assert_eq!(rendered_root_attr(module.surface(), "theme").as_deref(), Some(attr), "{polarity:?}");
        assert_eq!(find(module.surface(), "docs-root"), root, "{polarity:?}: re-themed in place, not rebuilt");
        assert_eq!(module.host().theme(), Theme::preset(polarity, Skin::Precision).with_tenant(TenantBrand::DOCS), "{polarity:?}");
    }
    assert!(
        !module.dispatch_direct_event(
            NV_MOD_SYSTEM_ENV_SERVICE_ID,
            EVENT_THEME_CHANGED,
            0,
            b"not a theme",
        ),
        "malformed payloads are ignored"
    );
    let raw_valid = os_theme(ColorScheme::Dark, ContrastLevel::Standard).to_repr_c_bytes();
    assert!(
        !module.dispatch_direct_event(
            HostServiceId(0xDEAD_BEEF),
            EVENT_THEME_CHANGED,
            0,
            &raw_valid,
        ),
        "unrelated service IDs are ignored"
    );
}

#[test]
fn native_module_routes_clipboard_and_theme_through_direct_host_with_memory_fallback() {
    use std::ffi::c_void;
    use std::sync::Arc;
    use nativeview_abi::{
        InterfaceId, NvDirectHostEnv, OwnedHostOps, SurfaceToken, NV_DIRECT_ABI_VERSION,
    };
    use nativeview_clipboard::{
        box_clipboard_host_ops, ClipboardBackend, MemoryClipboard,
        NvModClipboardHostOps, NV_MOD_CLIPBOARD_SCHEMA_HASH, NV_MOD_CLIPBOARD_SERVICE_ID,
    };
    use nativeview_system_env::{
        box_system_env_host_ops, LocaleSnapshot, MemorySystemEnv, NvModSystemEnvHostOps,
        NV_MOD_SYSTEM_ENV_SCHEMA_HASH,
    };

    struct LocalDirectEnv {
        clip_ops: OwnedHostOps<NvModClipboardHostOps>,
        env_ops: OwnedHostOps<NvModSystemEnvHostOps>,
    }

    unsafe extern "C" fn get_ops(
        ctx: *mut c_void,
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const c_void {
        if ctx.is_null() {
            return std::ptr::null();
        }
        // SAFETY: `ctx` points to a live `Box<LocalDirectEnv>` outliving the binding.
        let env = unsafe { &*(ctx as *const LocalDirectEnv) };
        if interface_id == InterfaceId(NV_MOD_CLIPBOARD_SERVICE_ID.raw())
            && schema_hash == NV_MOD_CLIPBOARD_SCHEMA_HASH
            && std::mem::size_of::<NvModClipboardHostOps>() >= expected_size
        {
            return env.clip_ops.as_ptr().cast();
        }
        if interface_id == InterfaceId(NV_MOD_SYSTEM_ENV_SERVICE_ID.raw())
            && schema_hash == NV_MOD_SYSTEM_ENV_SCHEMA_HASH
            && std::mem::size_of::<NvModSystemEnvHostOps>() >= expected_size
        {
            return env.env_ops.as_ptr().cast();
        }
        std::ptr::null()
    }

    let mut module = DocsSiteModule::create(SurfaceId::ROOT);
    let services = module.host().services().clone();
    let clip = services
        .clipboard()
        .expect("docs host exposes clipboard slot");

    // Pre-bind: falls back to in-memory clipboard without touching OS pasteboard.
    clip.write_text("unbound-fallback").expect("fallback write");
    assert_eq!(clip.read_text().unwrap().as_deref(), Some("unbound-fallback"));

    // Bind Direct-FFI host: clipboard writes route to host and theme syncs from host.
    let host_clip = Arc::new(MemoryClipboard::new());
    let host_env = Arc::new(MemorySystemEnv::with_initial(
        os_theme(ColorScheme::Light, ContrastLevel::Standard),
        LocaleSnapshot::default(),
    ));
    let direct_ctx = Box::new(LocalDirectEnv {
        clip_ops: box_clipboard_host_ops(Arc::clone(&host_clip)),
        env_ops: box_system_env_host_ops(host_env),
    });
    let raw_env = NvDirectHostEnv {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: std::mem::size_of::<NvDirectHostEnv>() as u32,
        surface: SurfaceToken::new(SurfaceId::ROOT, 1),
        env_ctx: (&*direct_ctx as *const LocalDirectEnv).cast_mut().cast(),
        get_host_ops: Some(get_ops),
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    };

    module.bind_direct_host(Some(raw_env));
    assert!(!module.host().theme().is_dark(), "bind_direct_host syncs Light theme from host");
    clip.write_text("direct-host-snippet").expect("direct host write");
    assert_eq!(
        host_clip.read_text().unwrap().as_deref(),
        Some("direct-host-snippet")
    );
    assert_eq!(clip.read_text().unwrap().as_deref(), Some("direct-host-snippet"));

    // Unbind: reverts cleanly to MemoryClipboard fallback.
    module.bind_direct_host(None);
    assert_eq!(clip.read_text().unwrap().as_deref(), Some("unbound-fallback"));

    // Drop-without-unbind: `DocsHost::drop` must clear the raw `NvDirectHostEnv` so surviving
    // `DocsHostServices` clones never dereference freed host memory.
    module.bind_direct_host(Some(raw_env));
    drop(module);
    drop(direct_ctx);
    assert_eq!(clip.read_text().unwrap().as_deref(), Some("unbound-fallback"));
    clip.write_text("post-drop-fallback").expect("post-drop fallback write");
    assert_eq!(clip.read_text().unwrap().as_deref(), Some("post-drop-fallback"));
}

/// Static pages paint the visitor's appearance before hydration: every non-base appearance
/// yields node overrides on real pages, the trees stay identical (zero hydration mismatches), and
/// the `<head>` carries the mode boot script, the chrome for all four appearances, and the
/// removable node overrides.
#[test]
fn static_ssr_ships_overrides_for_every_appearance() {
    let site = embedded_compiled_site();
    for route in [
        "/",
        "/progress",
        "/benchmarks",
        "/examples",
        "/docs/guides/ui-components",
        "/docs/reference/benchmarks",
    ] {
        let ssr = render_docs_ssr(&site, route, "", DocsViewport::desktop_default()).expect("SSR");
        assert!(ssr.head.contains(THEME_MODE_BOOT_SCRIPT), "{route}");
        assert!(ssr.head.contains(&format!("<style {APPEARANCE_STYLE_ATTR}>")), "{route}");
        for polarity in Polarity::ALL {
            let theme = Theme::preset(polarity, Skin::Precision).with_tenant(TenantBrand::DOCS);
            let canvas = theme.surface.canvas.hex().to_string();
            let focus = theme.border.focus.hex().to_string();
            let glow = theme
                .status
                .accent
                .text
                .with_alpha(if theme.is_dark() { 28 } else { 20 })
                .hex()
                .to_string();
            assert!(ssr.head.contains(&canvas), "{route}: chrome for {polarity:?} ({canvas})");
            assert!(
                ssr.head.contains(&format!(":focus-visible{{outline:2px solid {focus};outline-offset:2px;}}")),
                "{route}: focus ring for {polarity:?} ({focus})"
            );
            assert!(
                ssr.head.contains(&format!("[data-testid=\"landing-hero-glow\"]{{background:radial-gradient(ellipse 68% 58% at 50% 0%,{glow},transparent 72%);}}")),
                "{route}: hero glow for {polarity:?} ({glow})"
            );
        }
        for appearance in [
            Appearance { scheme: ColorScheme::Light, contrast: ContrastLevel::Standard },
            Appearance { scheme: ColorScheme::Dark, contrast: ContrastLevel::High },
            Appearance { scheme: ColorScheme::Light, contrast: ContrastLevel::High },
        ] {
            let rules = appearance_overrides(route, appearance).expect("identical trees");
            assert!(rules.len() > 10, "{route} {appearance:?}: {} overrides", rules.len());
            let scope = format!("html[data-nv-appearance=\"{}\"]", appearance_token(appearance));
            assert!(ssr.head.contains(&scope), "{route}: overrides scoped on {scope}");
            // `var(--nv-*)` colors (inline code, separators) restyle before hydration too.
            assert!(ssr.head.contains(&format!("{scope}:root{{--nv-")), "{route}: token palette for {scope}");
        }
        // Overrides carry only changed properties: a fraction of the page's own SSR CSS.
        let output = ssr.output();
        assert!(ssr.head.len() < 2 * output.style_css.len(), "{route}: head {} B vs SSR CSS {} B", ssr.head.len(), output.style_css.len());
    }
    // The boot script emits exactly the tokens the overrides are scoped on.
    assert!(THEME_MODE_BOOT_SCRIPT.contains(THEME_MODE_STORAGE_KEY));
    for token in ["\"dark\":\"light\"", "\"-hc\""] {
        assert!(THEME_MODE_BOOT_SCRIPT.contains(token), "{token}");
    }
}

/// Every visible text run on representative real pages (landing, gallery, guides with live
/// playgrounds, benchmarks) meets WCAG AA (AAA in high contrast) in all four polarities.
#[test]
fn every_rendered_text_run_on_site_pages_is_readable_in_all_four_polarities() {
    let mut failures = Vec::new();
    for route in [
        "/",
        "/progress",
        "/benchmarks",
        "/examples",
        "/docs/guides/ui-components",
        "/docs/guides/canvas-draw1",
        "/docs/guides/local-first-crdt",
        "/docs/reference/benchmarks",
    ] {
        let host = DocsHost::headless(true);
        let mut site = mount(&host, route);
        for (scheme, contrast, min) in [
            (ColorScheme::Light, ContrastLevel::Standard, 4.5),
            (ColorScheme::Dark, ContrastLevel::Standard, 4.5),
            (ColorScheme::Light, ContrastLevel::High, 7.0),
            (ColorScheme::Dark, ContrastLevel::High, 7.0),
        ] {
            host.publish_theme(os_theme(scheme, contrast));
            site.render();
            for v in text_contrast_violations(site.surface.store(), min) {
                failures.push(format!("{route} {scheme:?}/{contrast:?}: {:?} {:.2}", v.text, v.ratio));
            }
        }
    }
    assert!(failures.is_empty(), "{} low-contrast text runs:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn hero_code_panel_theme_reactive_puck_sync_custom_stiffness_and_plain_copy() {
    use nativeview_abi::{ColorRgba, EventFlags, Key64, TableEventInput};
    use nativeview_motion::MotionValues;
    use nativeview_engine::NodePublishOverride;
    use nativeview_tables::tables::{Accessibility, AriaTriState, Visual};
    use nativeview_test_support::text::{subtree_text, TextScope};
    use nativeview_ui::SliderEvent;

    let text_of = |site: &Site, tid: &str| {
        subtree_text(site.surface.store(), find(&site.surface, tid), TextScope::All)
    };
    let bg_of = |site: &Site, tid: &str| -> ColorRgba {
        let id = find(&site.surface, tid);
        ColorRgba::from(
            site.surface
                .store()
                .try_row::<Visual>(id)
                .expect("Visual row")
                .background(),
        )
    };

    let host = DocsHost::headless(false);
    host.publish_theme(os_theme(ColorScheme::Light, ContrastLevel::Standard));
    let mut site = mount(&host, "/");

    // 1. Rust code panel background updates reactively on Light <-> Dark toggle.
    site.press("hero-tab-code");
    let light = Theme::preset(Polarity::Light, Skin::Precision).with_tenant(TenantBrand::DOCS);
    let dark = Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS);
    assert_eq!(bg_of(&site, "hero-panel-code"), light.surface.sunken, "light mode code panel bg");

    host.publish_theme(os_theme(ColorScheme::Dark, ContrastLevel::Standard));
    site.render();
    assert_eq!(bg_of(&site, "hero-panel-code"), dark.surface.sunken, "dark mode code panel bg");

    let puck_tx = |site: &Site| -> f32 {
        let node = find(&site.surface, "hero-spring-puck");
        let mut ov = NodePublishOverride::default();
        MotionValues::global().with_arena_ref(|a| a.apply_bindings(node, &mut ov));
        ov.transform.translate_x
    };

    // 2. Switching Live -> Rust -> Live keeps puck_x synced with detent_right.
    site.press("hero-tab-live");
    assert!((puck_tx(&site) - (-56.0)).abs() < 0.1, "puck starts at -56, got {}", puck_tx(&site));
    site.press("hero-reduced-toggle");
    site.press("hero-impulse");
    let tx_after_impulse = puck_tx(&site);
    assert!((tx_after_impulse - 56.0).abs() < 0.1, "puck snapped to +56, got {tx_after_impulse}");

    site.press("hero-tab-code");
    site.press("hero-tab-live");
    let tx_after_roundtrip = puck_tx(&site);
    assert!(
        (tx_after_roundtrip - 56.0).abs() < 0.1,
        "puck must stay synced with detent_right after Live -> Rust -> Live, got {tx_after_roundtrip}"
    );

    // 3. Dragging hero-stiffness-slider to a custom value shows "Custom · ..." and clears preset pressed state.
    site.press("hero-reduced-toggle"); // back to normal motion
    let slider = find(&site.surface, "hero-stiffness-slider");
    let mut batch = EventBatchBuf::new();
    batch.push_event(
        TableEventInput {
            table: Key64::of("nv.slider"),
            surface: SurfaceId::ROOT,
            node: slider,
            timestamp: TimestampUs(site.frame * 16_000),
            flags: EventFlags::EMPTY,
            payload: [520.0_f32.to_bits(), 0, 0, 0, 0, 0],
        },
        SliderEvent::Change,
        &[],
    );
    assert!(site.surface.dispatch_events(batch.as_validated()));
    site.render();
    assert_eq!(text_of(&site, "hero-stiffness-val"), "520");
    assert!(
        text_of(&site, "hero-readout").starts_with("Custom ·"),
        "expected Custom readout, got {}",
        text_of(&site, "hero-readout")
    );
    for tid in ["hero-preset-snappy", "hero-preset-bouncy", "hero-preset-gentle"] {
        let pressed = site
            .surface
            .store()
            .try_row::<Accessibility>(find(&site.surface, tid))
            .and_then(|a| a.pressed());
        assert_eq!(pressed, Some(AriaTriState::False), "{tid} should not stay pressed on custom stiffness");
    }

    // 4. Landing footer & showcase strip use plain developer-facing prose (zero internal plumbing).
    let footer_text = text_of(&site, "landing-footer");
    let strip_text = text_of(&site, "landing-examples-strip");
    assert!(footer_text.contains("Web & SSR"), "{footer_text}");
    assert!(footer_text.contains("Server-rendered HTML with client hydration"), "{footer_text}");
    assert!(strip_text.contains("live scene inspection, and vector canvas drawing"), "{strip_text}");
    for banned in [
        "Web WASM & SSR",
        "Web WASM SSR from one binary ABI",
        "Zero-Flicker WASM Hydration",
        "time-travel CommandBuffer scrubbing",
        "NV_DRAW1",
        "NvCrdtDelta",
        "Fenwick",
        "Aether Workspace",
        "NV Kitchen Sink",
        "LIVE INTERACTIVE DEMOS",
        "5 Live Playgrounds",
        "SSR + Hydrate",
    ] {
        assert!(!footer_text.contains(banned) && !strip_text.contains(banned), "found stale copy: {banned}");
    }
}
