//! End-to-end tests for Studio Slice 3E Component Page overlay:
//! - Reactive scope & ambient context resolution inside the selected component use's scope
//! - Primary variants row + 1 row per secondary axis (no cross-product explosion)
//! - Forced pseudo-states row (`Default`, `Hover`, `Active`, `Focus`, `Disabled`)
//! - Labelled `AnyView` slot placeholders
//! - Honest `missing_inputs` data-only fallback for non-repeatable (`FnOnce`/non-`Clone`) & generic inputs
//! - Zero-remount surroundings updates (`dark`, `high_contrast`, `text_scale`, `preview_width`)
//! - Live Tier-1 `SourceEdits` propagation updating every instance of an edited variant arm simultaneously
//! - Release-build (`not(feature = "origins")`) zero-overhead guarantee

#[cfg(feature = "origins")]
mod with_origins {
    use core::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{
        ColorRgba, EventBatchBuf, FrameId, InteractionEvent, KeyEventInput, SurfaceId, TimestampUs,
    };
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_codec::NvEncode;
    use nativeview_engine::devtools::{
        ComponentAxisMeta, ComponentInfo, ComponentPageRequest, ComponentPageSurroundings,
        ComponentPropInfo, ComponentRecipeInfo,
    };
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_interop::traits::{use_trait, ColorScheme, HighContrast, TextScale, UiDensity};
    use nativeview_reactive::{provide_context, try_use_context, Callback, LocalSignal};
    use nativeview_store::NodeId;
    use nativeview_style::{recipe, SemanticColor, ThemeOverride, ThemeValues};
    use nativeview_style_live::{class_program, Code, Edit};
    use nativeview_tables::tables::{
        Accessibility, AriaRole, DebugId, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
        TextContent, Visual,
    };
    use nativeview_view::{
        component, view, AnyView, IntoAnyView, Node, OptProp, Prop, ReactiveSurface, ScopedTheme,
        Show, Text, TextProp, View,
    };

    #[derive(Clone)]
    struct StudioBannerCtx(&'static str);

    #[derive(Clone)]
    struct MountCounter(Rc<Cell<u32>>);

    recipe! {
        pub struct MetricCardRecipe {
            slots: { root, label },
            base: {
                root: "flex-col rounded-md border border-border",
                label: "text-sm font-semibold",
            },
            variants: {
                variant: {
                    Default => { root: "p-[12px] bg-[#112233] hover:bg-[#445566] disabled:opacity-50" },
                    Compact => { root: "p-[4px] bg-[#223344] hover:bg-[#556677] disabled:opacity-40" },
                },
                highlighted: bool {
                    true => { root: "border-[#ff00aa]" },
                },
            },
            default_variants: { variant: Default, highlighted: false },
        }
    }

    #[component]
    fn MetricCard(
        title: TextProp,
        #[prop(default)] variant: MetricCardVariant,
        #[prop(default)] highlighted: bool,
        #[prop(default)] icon: AnyView,
        children: AnyView,
    ) -> impl View {
        if let Some(counter) = try_use_context::<MountCounter>() {
            counter.0.set(counter.0.get() + 1);
        }
        let banner = try_use_context::<StudioBannerCtx>()
            .map(|c| c.0)
            .unwrap_or("NO_CTX");
        let look = MetricCardRecipeProps { variant, highlighted };
        view! {
            Node(test_id: "metric-root", class: MetricCardRecipe.root(look)) {
                Text(title, class: MetricCardRecipe.label(look))
                Text(banner)
                Node { {icon} }
                Node { {children} }
            }
        }
    }

    fn find_by_test_id(surface: &ReactiveSurface, tid: &str) -> Option<NodeId> {
        surface.store().live_nodes().find(|&id| {
            surface
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == tid)
        })
    }

    fn count_nodes_with_test_id(surface: &ReactiveSurface, tid: &str) -> usize {
        surface
            .store()
            .live_nodes()
            .filter(|&id| {
                surface
                    .store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == tid)
            })
            .count()
    }

    fn collect_descendants(surface: &ReactiveSurface, root: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            out.push(id);
            for &ch in surface.store().children(id) {
                stack.push(ch);
            }
        }
        out
    }

    fn subtree_has_text(surface: &ReactiveSurface, root: NodeId, exact: &str) -> bool {
        collect_descendants(surface, root).into_iter().any(|id| {
            surface
                .store()
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == exact)
        })
    }

    fn subtree_has_test_id(surface: &ReactiveSurface, root: NodeId, tid: &str) -> bool {
        collect_descendants(surface, root).into_iter().any(|id| {
            surface
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == tid)
        })
    }

    #[test]
    fn component_page_mounts_in_use_scope_renders_variants_axes_pseudo_placeholders_and_live_edits() {
        let mounts = Rc::new(Cell::new(0u32));
        let mounts_for_app = Rc::clone(&mounts);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            provide_context(StudioBannerCtx("AMBIENT_STUDIO_OK"));
            provide_context(MountCounter(mounts_for_app));
            view! {
                Node(test_id: "app-root") {
                    MetricCard(
                        title: "Revenue",
                        variant: MetricCardVariant::Compact,
                        highlighted: false,
                        icon: Text("★").into_any_view(),
                    ) {
                        Text("Live body")
                    }
                    MetricCard(title: "Latency", variant: MetricCardVariant::Default)
                }
            }
        });
        surface.reconcile(FrameId(1));
        assert_eq!(mounts.get(), 2, "two MetricCard uses initially mounted");

        // Find the first MetricCard use (Compact, with icon + children).
        let first_metric = find_by_test_id(&surface, "metric-root").expect("metric-root");
        let status = surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(first_metric.raw()),
                defined: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .expect("open Component Page");

        assert!(status.open);
        assert_eq!(status.component.as_deref(), Some("MetricCard"));
        assert_eq!(status.active_uses, 2);
        assert!(status.repeatable);
        assert!(status.missing_inputs.is_empty());
        assert_eq!(status.axes.len(), 2);
        assert_eq!(status.axes[0].name, "variant");
        assert_eq!(status.axes[0].cases, vec!["Default", "Compact"]);
        assert_eq!(status.axes[0].active_case, Some(1)); // Compact
        assert_eq!(status.axes[1].name, "highlighted");
        assert_eq!(status.axes[1].cases, vec!["false", "true"]);

        surface.reconcile(FrameId(2));

        // 1. Overlay mounted with header + live sections.
        let overlay = find_by_test_id(&surface, "nv-comp-page-overlay").expect("overlay mounted");
        assert!(subtree_has_text(&surface, overlay, "MetricCard"));
        assert!(subtree_has_text(&surface, overlay, "2 active uses"));

        // 2. Ambient context from selected use's reactive scope resolved identically!
        assert!(
            subtree_has_text(&surface, overlay, "AMBIENT_STUDIO_OK"),
            "Component Page must resolve ambient context provided above the selected use"
        );
        assert!(!subtree_has_text(&surface, overlay, "NO_CTX"));

        // 3. M6: App `test_id` (`metric-root`) stays strictly at 2 (never duplicated by previews),
        //    while preview clones get prefixed `nv-comp-page-preview::metric-root` (2 variants +
        //    2 secondary axis + 5 pseudo states = 9)!
        assert_eq!(count_nodes_with_test_id(&surface, "metric-root"), 2);
        assert_eq!(
            count_nodes_with_test_id(&surface, "nv-comp-page-preview::metric-root"),
            9,
            "expected 2 variants + 2 secondary axis + 5 pseudo states"
        );
        let var_default = find_by_test_id(&surface, "nv-comp-page-variant-Default").unwrap();
        let var_compact = find_by_test_id(&surface, "nv-comp-page-variant-Compact").unwrap();
        assert!(find_by_test_id(&surface, "nv-comp-page-axis-highlighted-false").is_some());
        assert!(find_by_test_id(&surface, "nv-comp-page-axis-highlighted-true").is_some());

        // 4. `AnyView` inputs (`icon` and `children`) render as labelled placeholders on previews.
        assert!(subtree_has_test_id(&surface, var_compact, "nv-comp-page-slot-children"));
        assert!(subtree_has_test_id(&surface, var_compact, "nv-comp-page-slot-icon"));
        assert!(subtree_has_text(&surface, var_compact, "children"));
        assert!(subtree_has_text(&surface, var_compact, "icon"));

        // 5. Forced pseudo-states row applies `:hover` and `:disabled` style rules live!
        let pseudo_default = find_by_test_id(&surface, "nv-comp-page-pseudo-default").unwrap();
        let pseudo_hover = find_by_test_id(&surface, "nv-comp-page-pseudo-hover").unwrap();
        let pseudo_disabled = find_by_test_id(&surface, "nv-comp-page-pseudo-disabled").unwrap();
        assert!(find_by_test_id(&surface, "nv-comp-page-pseudo-active").is_some());
        assert!(find_by_test_id(&surface, "nv-comp-page-pseudo-focus").is_some());

        let metric_in = |s: &ReactiveSurface, cell: NodeId| {
            collect_descendants(s, cell)
                .into_iter()
                .find(|&id| {
                    s.store()
                        .try_row::<DebugId>(id)
                        .is_some_and(|d| d.test_id() == "nv-comp-page-preview::metric-root")
                })
                .expect("metric-root inside cell")
        };
        let default_node = metric_in(&surface, pseudo_default);
        let hover_node = metric_in(&surface, pseudo_hover);
        let disabled_node = metric_in(&surface, pseudo_disabled);

        // Compact base bg is #223344, hover bg is #556677, disabled opacity is 0.4.
        assert_eq!(
            surface.store().row::<Visual>(default_node).background(),
            ColorRgba::rgb(0x22, 0x33, 0x44).into()
        );
        assert_eq!(
            surface.store().row::<Visual>(hover_node).background(),
            ColorRgba::rgb(0x55, 0x66, 0x77).into()
        );
        assert!(
            (surface.store().row::<Visual>(disabled_node).opacity() - 0.4).abs() < 1e-4,
            "disabled opacity should be 0.4"
        );
        assert!(surface.store().row::<Interaction>(disabled_node).disabled());

        // 6. Surroundings update causes ZERO remounts AND preserves forced hover style (H4)!
        let mounts_before_surroundings = mounts.get();
        let updated = surface
            .component_page(&ComponentPageRequest::UpdateSurroundings(
                ComponentPageSurroundings {
                    dark: Some(true),
                    high_contrast: Some(true),
                    text_scale: Some(1.5),
                    preview_width: Some(390.0),
                    interactive: false,
                },
            ))
            .expect("update surroundings");
        assert_eq!(updated.surroundings.dark, Some(true));
        assert_eq!(updated.surroundings.high_contrast, Some(true));
        assert_eq!(updated.surroundings.text_scale, Some(1.5));
        surface.reconcile(FrameId(3));
        assert_eq!(
            mounts.get(),
            mounts_before_surroundings,
            "surroundings changes must NEVER remount the Component Page or its component instances"
        );
        assert_eq!(
            surface.store().row::<Visual>(hover_node).background(),
            ColorRgba::rgb(0x55, 0x66, 0x77).into(),
            "forced hover style must survive dark + high-contrast surroundings toggle"
        );

        // 7. Live Tier-1 `SourceEdits` on the `Compact` arm updates ALL mounted `Compact` instances
        //    on the Component Page simultaneously while leaving `Default` untouched!
        let compact_var_node = metric_in(&surface, var_compact);
        let default_var_node = metric_in(&surface, var_default);
        assert_eq!(surface.store().row::<Layout>(compact_var_node).padding_left().value(), 4.0);
        assert_eq!(surface.store().row::<Layout>(default_var_node).padding_left().value(), 12.0);

        // Locate the exact recorded `Location` of the `Compact` arm's class literal from `compact_var_node`.
        let compact_origin = surface.origin_of(compact_var_node, true);
        let pad_place = compact_origin
            .fields
            .iter()
            .find(|f| f.field == "padding_left")
            .and_then(|f| f.places.first())
            .expect("padding_left origin place on Compact variant");

        let edited_prog = class_program("p-[24px] bg-[#223344] hover:bg-[#556677] disabled:opacity-40")
            .expect("compile edited class");
        let edits = vec![Edit {
            file: pad_place.file.clone(),
            line: pad_place.line,
            column: pad_place.col,
            code: Code::Style(edited_prog),
        }];
        surface
            .set_source_edits(&edits.encode_to_vec().unwrap())
            .expect("apply Tier-1 edit");
        surface.reconcile(FrameId(4));

        // EVERY Compact instance (app use, Variants->Compact, Secondary axis rows, Pseudo rows) updated to 24px!
        assert_eq!(surface.store().row::<Layout>(first_metric).padding_left().value(), 24.0);
        assert_eq!(surface.store().row::<Layout>(compact_var_node).padding_left().value(), 24.0);
        assert_eq!(surface.store().row::<Layout>(default_node).padding_left().value(), 24.0);
        assert_eq!(surface.store().row::<Layout>(hover_node).padding_left().value(), 24.0);
        // Hover state rule still stays applied on top of the Tier-1 edited style!
        assert_eq!(
            surface.store().row::<Visual>(hover_node).background(),
            ColorRgba::rgb(0x55, 0x66, 0x77).into()
        );
        // `Default` variant instance stays at 12px!
        assert_eq!(surface.store().row::<Layout>(default_var_node).padding_left().value(), 12.0);

        // 8. Close cleanly removes the overlay and leaves only the 2 app uses.
        let closed = surface
            .component_page(&ComponentPageRequest::Close)
            .expect("close");
        assert!(!closed.open);
        surface.reconcile(FrameId(5));
        assert!(find_by_test_id(&surface, "nv-comp-page-overlay").is_none());
        assert_eq!(count_nodes_with_test_id(&surface, "metric-root"), 2);
    }

    struct NonCloneToken(u32);

    #[component]
    fn OneShotAction(
        label: TextProp,
        token: NonCloneToken,
        on_fire: Box<dyn FnOnce()>,
    ) -> impl View {
        let _ = (token.0, on_fire);
        view! { Node(test_id: "oneshot-root") { Text(label) } }
    }

    #[component]
    fn GenericBox<T: core::fmt::Debug>(value: T) -> impl View {
        let text = format!("{value:?}");
        view! { Node(test_id: "generic-root") { Text(text) } }
    }

    #[test]
    fn non_repeatable_and_generic_components_report_missing_inputs_without_panicking() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            view! {
                Node {
                    OneShotAction(
                        label: "Deploy",
                        token: NonCloneToken(7),
                        on_fire: Box::new(|| {}),
                    )
                    GenericBox(value: 42u32)
                }
            }
        });
        surface.reconcile(FrameId(1));

        // Non-repeatable concrete component lists exact missing input names.
        let oneshot = find_by_test_id(&surface, "oneshot-root").unwrap();
        let status = surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(oneshot.raw()),
                defined: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: Some(ComponentInfo {
                    name: "OneShotAction".into(),
                    file: "src/action.rs".into(),
                    line: 10,
                    col: 8,
                    props: vec![
                        ComponentPropInfo {
                            name: "label".into(),
                            ty: "TextProp".into(),
                            default: None,
                            required: true,
                        },
                        ComponentPropInfo {
                            name: "token".into(),
                            ty: "NonCloneToken".into(),
                            default: None,
                            required: true,
                        },
                    ],
                    recipe: None,
                    uses: vec![],
                    shared: vec![],
                }),
            })
            .unwrap();
        assert!(status.open);
        assert!(!status.repeatable);
        assert_eq!(status.missing_inputs, vec!["token", "on_fire"]);

        surface.reconcile(FrameId(2));
        let overlay = find_by_test_id(&surface, "nv-comp-page-data-only").expect("data-only view");
        let banner = find_by_test_id(&surface, "nv-comp-page-missing-inputs").expect("missing banner");
        assert!(subtree_has_text(
            &surface,
            banner,
            "Data-only view — non-repeatable inputs: token, on_fire"
        ));
        assert!(subtree_has_test_id(&surface, overlay, "nv-comp-page-meta-props"));

        // Generic component also mounts and opens cleanly as data-only without added bounds!
        let generic = find_by_test_id(&surface, "generic-root").unwrap();
        let gen_status = surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(generic.raw()),
                defined: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        assert!(gen_status.open);
        assert!(!gen_status.repeatable);
        assert_eq!(gen_status.missing_inputs, vec!["value"]);
        surface.reconcile(FrameId(3));
        assert!(find_by_test_id(&surface, "nv-comp-page-data-only").is_some());

        // Never-mounted component with static metadata also renders a clean data-only page!
        let unmounted = surface
            .component_page(&ComponentPageRequest::Open {
                node_id: None,
                defined: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: Some(ComponentInfo {
                    name: "UnmountedDrawer".into(),
                    file: "src/drawer.rs".into(),
                    line: 12,
                    col: 8,
                    props: vec![],
                    recipe: Some(ComponentRecipeInfo {
                        name: "DrawerRecipe".into(),
                        slots: vec!["root".into()],
                        axes: vec![ComponentAxisMeta {
                            name: "side".into(),
                            enum_name: "DrawerSide".into(),
                            cases: vec!["Left".into(), "Right".into()],
                            default: Some("Left".into()),
                        }],
                    }),
                    uses: vec![],
                    shared: vec![],
                }),
            })
            .unwrap();
        assert!(unmounted.open);
        assert_eq!(unmounted.active_uses, 0);
        assert!(!unmounted.repeatable);
        surface.reconcile(FrameId(4));
        let ov = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        assert!(subtree_has_text(&surface, ov, "UnmountedDrawer"));
        assert!(subtree_has_text(&surface, ov, "Not mounted"));
        assert!(find_by_test_id(&surface, "nv-comp-page-meta-recipe").is_some());
    }

    #[component]
    fn TraitProbe() -> impl View {
        view! {
            Node(test_id: "trait-probe") {
                Text(move || {
                    let dark = matches!(use_trait::<ColorScheme>(), ColorScheme::Dark);
                    let hc = use_trait::<HighContrast>();
                    let scale = use_trait::<TextScale>();
                    let density = match use_trait::<UiDensity>() {
                        UiDensity::Compact => "compact",
                        UiDensity::Comfortable => "comfortable",
                        UiDensity::Spacious => "spacious",
                    };
                    format!("dark={dark} hc={hc} scale={scale:.2} density={density}")
                })
            }
        }
    }

    #[test]
    fn surroundings_update_drives_trait_scope_reactively_without_silent_density_switch() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            view! { TraitProbe() }
        });
        surface.reconcile(FrameId(1));
        let probe = find_by_test_id(&surface, "trait-probe").unwrap();
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(probe.raw()),
                defined: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(2));
        let overlay = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        assert!(subtree_has_text(&surface, overlay, "dark=false hc=false scale=1.00 density=comfortable"));

        // M5: Narrow width 390px MUST NOT silently flip UiDensity to Spacious!
        surface
            .component_page(&ComponentPageRequest::UpdateSurroundings(
                ComponentPageSurroundings {
                    dark: Some(true),
                    high_contrast: Some(true),
                    text_scale: Some(1.75),
                    preview_width: Some(390.0),
                    interactive: false,
                },
            ))
            .unwrap();
        surface.reconcile(FrameId(3));
        assert!(subtree_has_text(&surface, overlay, "dark=true hc=true scale=1.75 density=comfortable"));
        assert_eq!(
            ComponentPageSurroundings {
                preview_width: Some(2560.0),
                ..ComponentPageSurroundings::default()
            }
            .effective_preview_width(ComponentPageSurroundings::MAX_SHEET_WIDTH),
            Some(ComponentPageSurroundings::MAX_SHEET_WIDTH)
        );
    }

    // --- C1: Isolated per-cell reactive scope so `provide_context` never leaks into siblings ---

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct CellContextTag(&'static str);

    #[component]
    fn ContextReaderChild() -> impl View {
        let tag = try_use_context::<CellContextTag>().map_or("MISSING", |t| t.0);
        view! { Node { Text(tag) } }
    }

    #[component]
    fn ContextProvidingCard(#[prop(default = MetricCardVariant::Default)] variant: MetricCardVariant) -> impl View {
        let label = match variant {
            MetricCardVariant::Default => "CTX_DEFAULT_ONLY",
            MetricCardVariant::Compact => "CTX_COMPACT_ONLY",
        };
        provide_context(CellContextTag(label));
        view! {
            Node(test_id: "ctx-provider-card") {
                ContextReaderChild()
            }
        }
    }

    #[test]
    fn c1_preview_cells_run_in_isolated_child_scopes_without_context_leakage() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            view! { ContextProvidingCard(variant: MetricCardVariant::Default) }
        });
        surface.reconcile(FrameId(1));
        let card = find_by_test_id(&surface, "ctx-provider-card").unwrap();
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(card.raw()),
                defined: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(2));

        let cell_default = find_by_test_id(&surface, "nv-comp-page-variant-Default").unwrap();
        let cell_compact = find_by_test_id(&surface, "nv-comp-page-variant-Compact").unwrap();
        assert!(subtree_has_text(&surface, cell_default, "CTX_DEFAULT_ONLY"));
        assert!(!subtree_has_text(&surface, cell_default, "CTX_COMPACT_ONLY"));
        assert!(subtree_has_text(&surface, cell_compact, "CTX_COMPACT_ONLY"));
        assert!(!subtree_has_text(&surface, cell_compact, "CTX_DEFAULT_ONLY"));
    }

    // --- C2 + H4: Inherit dark + custom brand tokens AND preserve forced hover across theme toggle ---

    #[component]
    fn BrandedButton(#[prop(default = false)] compact: bool) -> impl View {
        let _ = compact;
        view! {
            Node(
                test_id: "branded-btn",
                class: "bg-card text-foreground hover:bg-primary",
            ) {
                Text("Brand")
            }
        }
    }

    #[test]
    fn c2_and_h4_inherit_dark_brand_tokens_and_keep_forced_hover_after_theme_switch() {
        let custom_card = ColorRgba::rgb(0x11, 0x22, 0x33);
        let custom_brand = ColorRgba::rgb(0xE1, 0x1D, 0x48);
        let mut ov = ThemeOverride::new();
        ov.colors[SemanticColor::Card.index()] = Some(custom_card);
        ov.colors[SemanticColor::Primary.index()] = Some(custom_brand);
        let dark_brand = ThemeValues::dark().with_override(&ov);

        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 },
        );
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            ScopedTheme::new(dark_brand.clone()).children(view! { BrandedButton() })
        });
        let c1 = surface.reconcile(FrameId(1)).clone();
        headless.commit(surface.store(), &c1).unwrap();
        let app_btn = find_by_test_id(&surface, "branded-btn").unwrap();
        assert_eq!(headless.effective_visual(surface.store(), app_btn).background, custom_card);

        // C2: Opening with default surroundings preserves exact dark custom `bg-card` & `hover:bg-primary`.
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(app_btn.raw()),
                defined: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        let c2 = surface.reconcile(FrameId(2)).clone();
        headless.commit(surface.store(), &c2).unwrap();

        let pseudo_default = find_by_test_id(&surface, "nv-comp-page-pseudo-default").unwrap();
        let pseudo_hover = find_by_test_id(&surface, "nv-comp-page-pseudo-hover").unwrap();
        let find_btn = |s: &ReactiveSurface, cell: NodeId| {
            collect_descendants(s, cell)
                .into_iter()
                .find(|&id| {
                    s.store()
                        .try_row::<DebugId>(id)
                        .is_some_and(|d| d.test_id() == "nv-comp-page-preview::branded-btn")
                })
                .expect("preview branded-btn")
        };
        let def_btn = find_btn(&surface, pseudo_default);
        let hov_btn = find_btn(&surface, pseudo_hover);
        assert_eq!(
            headless.effective_visual(surface.store(), def_btn).background,
            custom_card,
            "C2: Default surroundings must inherit dark custom bg-card token"
        );
        assert_eq!(
            headless.effective_visual(surface.store(), hov_btn).background,
            custom_brand,
            "Hover cell should show custom brand primary color"
        );

        // H4: Switch to Light mode -> Default switches to light card bg, Hover stays distinct (brand primary)!
        surface
            .component_page(&ComponentPageRequest::UpdateSurroundings(
                ComponentPageSurroundings {
                    dark: Some(false),
                    ..ComponentPageSurroundings::default()
                },
            ))
            .unwrap();
        let c3 = surface.reconcile(FrameId(3)).clone();
        headless.commit(surface.store(), &c3).unwrap();

        let light_def_bg = headless.effective_visual(surface.store(), def_btn).background;
        let light_hov_bg = headless.effective_visual(surface.store(), hov_btn).background;
        assert_ne!(light_def_bg, custom_card);
        assert_ne!(
            light_hov_bg, light_def_bg,
            "H4: Forced hover background must stay distinct from default after light/dark switch"
        );
    }

    // --- H6 + M3 + M6: Modal focus/Escape (respecting prevent_default), inert previews, stripped id ---

    #[component]
    fn DangerActionButton(on_delete: Callback<()>, #[prop(default = false)] swallow_esc: bool) -> impl View {
        Node::new()
            .debug_id("danger-dom-anchor")
            .test_id("danger-btn")
            .on_press(move |_| {
                let _ = on_delete.try_call(());
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if swallow_esc && cx.event().key() == "Escape" {
                    cx.prevent_default();
                }
            })
            .child(Text("Delete"))
    }

    #[test]
    fn h6_m3_m6_escape_focus_inert_previews_and_stripped_ids() {
        let deleted = Rc::new(Cell::new(0u32));
        let d_cb = Rc::clone(&deleted);
        let swallow = Rc::new(Cell::new(false));
        let sw_init = Rc::clone(&swallow);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let cb = Callback::new(move |()| d_cb.set(d_cb.get() + 1));
            view! {
                Node(test_id: "app-outer") {
                    DangerActionButton(on_delete: cb, swallow_esc: sw_init.get())
                }
            }
        });
        surface.reconcile(FrameId(1));

        let app_outer = find_by_test_id(&surface, "app-outer").unwrap();
        let app_btn = find_by_test_id(&surface, "danger-btn").unwrap();
        assert_eq!(surface.store().row::<DebugId>(app_btn).id(), "danger-dom-anchor");

        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(app_btn.raw()),
                defined: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(2));

        let overlay = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        let sheet = find_by_test_id(&surface, "nv-comp-page-sheet").unwrap();
        // H6: Overlay carries Modal + OPEN + BACKDROP_SCRIM + CLOSE_ON_ESCAPE, autofocus, aria-modal.
        let ov_row = surface.store().row::<Overlay>(overlay);
        assert_eq!(ov_row.layer(), OverlayLayer::Modal);
        assert!(ov_row.options().contains(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE));
        assert!(surface.store().row::<Interaction>(overlay).autofocus());
        assert_eq!(surface.store().row::<Accessibility>(sheet).role(), Some(AriaRole::Dialog));
        assert!(surface.store().row::<Accessibility>(sheet).modal());

        // M6: Preview clone stripped `DebugId::id` and prefixed `DebugId::test_id`.
        let preview_btn = find_by_test_id(&surface, "nv-comp-page-preview::danger-btn")
            .expect("prefixed preview button");
        assert_eq!(surface.store().row::<DebugId>(preview_btn).id(), "");
        assert_eq!(count_nodes_with_test_id(&surface, "danger-btn"), 1);

        // M3: Clicking preview button while inert (`interactive: false`) MUST NOT fire `on_delete`!
        let mut press_batch = EventBatchBuf::new();
        press_batch.push_press(SurfaceId::ROOT, preview_btn, TimestampUs(1), 0.0, 0.0);
        surface.dispatch_events(press_batch.as_validated());
        assert_eq!(deleted.get(), 0, "M3: inert preview cell must NOT fire app callback");

        // Opting into `interactive: true` allows clicks through.
        surface
            .component_page(&ComponentPageRequest::UpdateSurroundings(
                ComponentPageSurroundings {
                    interactive: true,
                    ..ComponentPageSurroundings::default()
                },
            ))
            .unwrap();
        surface.reconcile(FrameId(3));
        let mut press_batch2 = EventBatchBuf::new();
        press_batch2.push_press(SurfaceId::ROOT, preview_btn, TimestampUs(2), 0.0, 0.0);
        surface.dispatch_events(press_batch2.as_validated());
        assert_eq!(deleted.get(), 1, "interactive=true should allow clicking preview");

        // H6a: Escape dispatched while focus is on `app_outer` (outside overlay) closes overlay!
        let mut esc_batch = EventBatchBuf::new();
        esc_batch.push_key_down(KeyEventInput::new(
            SurfaceId::ROOT,
            app_outer,
            TimestampUs(3),
            "Escape",
        ));
        surface.dispatch_events(esc_batch.as_validated());
        surface.reconcile(FrameId(4));
        assert!(
            find_by_test_id(&surface, "nv-comp-page-overlay").is_none(),
            "H6: Escape when focus is elsewhere must close the Component Page"
        );

        // H6b: Escape handled with `prevent_default()` inside a preview cell must NOT close!
        let mut surface_swallow = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let cb = Callback::new(|()| {});
            view! { DangerActionButton(on_delete: cb, swallow_esc: true) }
        });
        surface_swallow.reconcile(FrameId(1));
        let btn2 = find_by_test_id(&surface_swallow, "danger-btn").unwrap();
        surface_swallow
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(btn2.raw()),
                defined: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface_swallow.reconcile(FrameId(2));
        let true_cell = find_by_test_id(&surface_swallow, "nv-comp-page-variant-true").unwrap();
        let preview_btn2 = collect_descendants(&surface_swallow, true_cell)
            .into_iter()
            .find(|&id| {
                surface_swallow
                    .store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == "nv-comp-page-preview::danger-btn")
            })
            .expect("swallow_esc=true preview button");
        let mut esc_swallow = EventBatchBuf::new();
        esc_swallow.push_key_down(KeyEventInput::new(
            SurfaceId::ROOT,
            preview_btn2,
            TimestampUs(4),
            "Escape",
        ));
        surface_swallow.dispatch_events(esc_swallow.as_validated());
        surface_swallow.reconcile(FrameId(3));
        assert!(
            find_by_test_id(&surface_swallow, "nv-comp-page-overlay").is_some(),
            "H6: Escape with prevent_default() inside a preview must NOT close the Component Page"
        );
    }

    // --- M1 + M4 + LOW: Live active_case, unset OptProp, 0 eager Prop::Derived evals, Rc::try_unwrap, unmount status clear ---

    #[component]
    fn LiveAxisCard(
        variant: Prop<MetricCardVariant>,
        #[prop(default)] opt_flag: OptProp<bool>,
        #[prop(default)] unread_derived: Prop<MetricCardVariant>,
    ) -> impl View {
        let _ = (variant, opt_flag, unread_derived);
        view! { Node(test_id: "live-axis-card") { Text("Axis") } }
    }

    #[component]
    fn OwnedRcConsumer(handle: Rc<String>, ok: Rc<Cell<bool>>) -> impl View {
        // Must succeed with strong_count == 1 even in dev `origins` builds!
        let unwrapped = Rc::try_unwrap(handle).is_ok();
        ok.set(unwrapped);
        view! { Node(test_id: "rc-consumer") { Text("RC") } }
    }

    #[test]
    fn m1_m4_low_live_active_case_unset_optprop_lazy_derived_rc_unwrap_and_unmount_clear() {
        let var_sig_slot: Rc<Cell<Option<LocalSignal<MetricCardVariant>>>> = Rc::new(Cell::new(None));
        let show_sig_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
        let derived_evals = Rc::new(Cell::new(0u32));
        let rc_unwrap_ok = Rc::new(Cell::new(false));

        let vs = Rc::clone(&var_sig_slot);
        let ss = Rc::clone(&show_sig_slot);
        let evals = Rc::clone(&derived_evals);
        let unwrap_flag = Rc::clone(&rc_unwrap_ok);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let var_sig = LocalSignal::new(MetricCardVariant::Default);
            let show_sig = LocalSignal::new(true);
            vs.set(Some(var_sig));
            ss.set(Some(show_sig));
            let unread = Prop::Derived(Box::new(move || {
                evals.set(evals.get() + 1);
                MetricCardVariant::Compact
            }));
            let unique_rc = Rc::new("exclusive".to_owned());
            let unread_cell = std::cell::Cell::new(Some(unread));
            Node::new()
                .child(Show::new(
                    move || show_sig.get(),
                    move || {
                        let u = unread_cell
                            .take()
                            .unwrap_or(Prop::Static(MetricCardVariant::Default));
                        view! {
                            LiveAxisCard(
                                variant: var_sig,
                                opt_flag: OptProp::Static(None),
                                unread_derived: u,
                            )
                        }
                    },
                ))
                .child(view! { OwnedRcConsumer(handle: unique_rc, ok: unwrap_flag) })
        });
        surface.reconcile(FrameId(1));

        // M4a: Unread `Prop::Derived` closure was evaluated ZERO times during capture/mount!
        assert_eq!(derived_evals.get(), 0, "M4: capture must NOT eagerly evaluate Prop::Derived");
        // M4b: `Rc::try_unwrap` succeeded inside the component (strong count not bumped by capture)!
        assert!(rc_unwrap_ok.get(), "M4: Rc::try_unwrap must succeed in dev `origins` builds");

        // Opening Rc consumer reports `handle` as missing input cleanly.
        let rc_node = find_by_test_id(&surface, "rc-consumer").unwrap();
        let rc_st = surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(rc_node.raw()),
                defined: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        assert!(!rc_st.repeatable);
        assert!(rc_st.missing_inputs.contains(&"handle".to_owned()));

        // M1: Open on LiveAxisCard -> `variant` active_case is Some(0), unset `opt_flag` is None!
        let card = find_by_test_id(&surface, "live-axis-card").unwrap();
        let st = surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(card.raw()),
                defined: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        assert_eq!(st.axes[0].active_case, Some(0));
        assert_eq!(st.axes[1].name, "opt_flag");
        assert_eq!(st.axes[1].active_case, None, "M1: unset OptProp must report active_case = None");
        surface.reconcile(FrameId(2));

        let cell_default = find_by_test_id(&surface, "nv-comp-page-variant-Default").unwrap();
        let cell_compact = find_by_test_id(&surface, "nv-comp-page-variant-Compact").unwrap();
        let opt_false = find_by_test_id(&surface, "nv-comp-page-axis-opt_flag-false").unwrap();
        let opt_true = find_by_test_id(&surface, "nv-comp-page-axis-opt_flag-true").unwrap();
        assert!(subtree_has_test_id(&surface, cell_default, "nv-comp-page-selected-badge"));
        assert!(!subtree_has_test_id(&surface, cell_compact, "nv-comp-page-selected-badge"));
        assert!(!subtree_has_test_id(&surface, opt_false, "nv-comp-page-selected-badge"));
        assert!(!subtree_has_test_id(&surface, opt_true, "nv-comp-page-selected-badge"));

        // M1: Mutating the live signal updates the Selected badge & Status reactively!
        surface.run_in_runtime(|| {
            var_sig_slot.get().unwrap().set(MetricCardVariant::Compact);
        });
        surface.reconcile(FrameId(3));
        assert!(!subtree_has_test_id(&surface, cell_default, "nv-comp-page-selected-badge"));
        assert!(subtree_has_test_id(&surface, cell_compact, "nv-comp-page-selected-badge"));
        let live_st = surface.component_page(&ComponentPageRequest::Status).unwrap();
        assert_eq!(live_st.axes[0].active_case, Some(1));

        // LOW: Unmounting the target component tears down the overlay AND clears stale status fields!
        surface.run_in_runtime(|| {
            show_sig_slot.get().unwrap().set(false);
        });
        surface.reconcile(FrameId(4));
        assert!(find_by_test_id(&surface, "nv-comp-page-overlay").is_none());
        let after_unmount = surface.component_page(&ComponentPageRequest::Status).unwrap();
        assert!(!after_unmount.open);
        assert_eq!(after_unmount.component, None);
        assert_eq!(after_unmount.active_uses, 0);
        assert!(after_unmount.axes.is_empty());
    }
}

#[cfg(not(feature = "origins"))]
mod without_origins {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_view::{component, view, ReactiveSurface, TextProp, View};

    struct MoveOnly(u32);

    #[component]
    fn ReleaseCard(title: TextProp, token: MoveOnly) -> impl View {
        let _ = token.0;
        view! { Node(test_id: "release-card") { Text(title) } }
    }

    #[test]
    fn release_build_mounts_without_origins_capture_overhead() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            view! { ReleaseCard(title: "Zero overhead", token: MoveOnly(1)) }
        });
        surface.reconcile(FrameId(1));
        assert!(surface.store().live_nodes().count() >= 2);
        #[cfg(feature = "devtools")]
        {
            let err = surface
                .component_page(&nativeview_engine::devtools::ComponentPageRequest::Status)
                .unwrap_err();
            assert!(err.contains("origins"), "{err}");
        }
    }
}
