//! End-to-end tests for Studio Slice 3E Component Page overlay:
//! - Reactive scope & ambient context resolution inside the selected component use's scope
//! - Primary variants row + 1 row per secondary axis (no cross-product explosion)
//! - Forced pseudo-states row (`Default`, `Hover`, `Active`, `Focus`, `Disabled`)
//! - Labelled `AnyView` slot placeholders
//! - Honest `missing_inputs` data-only fallback for non-repeatable (`FnOnce`/non-`Clone`) & generic inputs
//! - Zero-remount surroundings updates (`dark`, `high_contrast`, `text_scale`, `preview_width`)
//! - Live Tier-1 `SourceEdits` propagation updating every instance of an edited variant arm simultaneously
//! - Release-build (`not(feature = "origins")`) zero-overhead guarantee
#![cfg(test)]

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
    use nativeview_style::{recipe, tw, SemanticColor, ThemeOverride, ThemeValues};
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
                stack_index: None,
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
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: Some(Box::new(ComponentInfo {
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
                })),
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
                stack_index: None,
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
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: Some(Box::new(ComponentInfo {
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
                })),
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
                stack_index: None,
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
                stack_index: None,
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
                stack_index: None,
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
                stack_index: None,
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
        let preview_btn_live = find_by_test_id(&surface, "nv-comp-page-preview::danger-btn")
            .expect("live preview button after interactive=true remount");
        let mut press_batch2 = EventBatchBuf::new();
        press_batch2.push_press(SurfaceId::ROOT, preview_btn_live, TimestampUs(2), 0.0, 0.0);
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

        // H6b: Escape handled with `prevent_default()` inside an interactive preview cell must NOT close!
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
                stack_index: None,
                surroundings: ComponentPageSurroundings {
                    interactive: true,
                    ..ComponentPageSurroundings::default()
                },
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
                stack_index: None,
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
                stack_index: None,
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

    // --- #1: Inert preview suppresses Enter/typing/focus & Tab order; Interactive restores ---

    #[component]
    fn InteractiveFormItem(
        on_press: Callback<()>,
        on_change: Callback<()>,
    ) -> impl View {
        let on_key_press = on_press;
        let on_focus_change = on_change;
        Node::new()
            .test_id("form-item")
            .child(
                Node::new()
                    .test_id("form-btn")
                    .aria(nativeview_view::AriaProps::new().role(nativeview_tables::tables::AriaRole::Button))
                    .on_press(move |_| on_press.call(()))
                    .on_key(InteractionEvent::KeyDown, move |cx| {
                        if cx.event().key() == "Enter" {
                            on_key_press.call(());
                        }
                    })
                    .child(Text("Delete")),
            )
            .child(
                Node::new()
                    .test_id("form-input")
                    .on_key(InteractionEvent::KeyDown, move |_| on_change.call(()))
                    .on_focus(move |_| on_focus_change.call(()))
                    .child(Text("Input")),
            )
    }

    #[test]
    fn inert_preview_blocks_keyboard_input_focus_and_tab_order_until_interactive() {
        let pressed = Rc::new(Cell::new(0u32));
        let changed = Rc::new(Cell::new(0u32));
        let p_c = Rc::clone(&pressed);
        let c_c = Rc::clone(&changed);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let on_p = Callback::new(move |()| p_c.set(p_c.get() + 1));
            let on_c = Callback::new(move |()| c_c.set(c_c.get() + 1));
            view! { InteractiveFormItem(on_press: on_p, on_change: on_c) }
        });
        surface.reconcile(FrameId(1));
        let item = find_by_test_id(&surface, "form-item").unwrap();
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(item.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(2));

        let cell = find_by_test_id(&surface, "nv-comp-page-variant-Default").unwrap();
        let preview_btn = collect_descendants(&surface, cell)
            .into_iter()
            .find(|&id| {
                surface
                    .store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == "nv-comp-page-preview::form-btn")
            })
            .expect("preview form-btn");
        let preview_input = collect_descendants(&surface, cell)
            .into_iter()
            .find(|&id| {
                surface
                    .store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == "nv-comp-page-preview::form-input")
            })
            .expect("preview form-input");

        // Inert preview nodes are completely non-focusable and non-tabbable!
        assert!(!nativeview_engine::is_focusable_self(surface.store(), preview_btn));
        assert!(!nativeview_engine::is_tabbable_self(surface.store(), preview_btn));
        assert!(!nativeview_engine::is_focusable_self(surface.store(), preview_input));
        assert!(!nativeview_engine::is_tabbable_self(surface.store(), preview_input));

        // Enter on inert button + typing/focus on inert input MUST NOT fire app callbacks!
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, preview_btn, TimestampUs(1), "Enter"));
        batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, preview_input, TimestampUs(2), "a"));
        surface.dispatch_events(batch.as_validated());
        assert_eq!(pressed.get(), 0, "Enter on inert preview button must not fire on_press");
        assert_eq!(changed.get(), 0, "typing on inert preview input must not fire on_change");

        // Toggling interactive = true remounts preview cleanly with focusability & callbacks restored!
        surface
            .component_page(&ComponentPageRequest::UpdateSurroundings(
                ComponentPageSurroundings {
                    interactive: true,
                    ..ComponentPageSurroundings::default()
                },
            ))
            .unwrap();
        surface.reconcile(FrameId(3));

        let preview_btn_live = collect_descendants(&surface, cell)
            .into_iter()
            .find(|&id| {
                surface
                    .store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == "nv-comp-page-preview::form-btn")
            })
            .expect("live preview form-btn");
        assert!(nativeview_engine::is_focusable_self(surface.store(), preview_btn_live));
        assert!(nativeview_engine::is_tabbable_self(surface.store(), preview_btn_live));

        let mut batch2 = EventBatchBuf::new();
        batch2.push_key_down(KeyEventInput::new(
            SurfaceId::ROOT,
            preview_btn_live,
            TimestampUs(3),
            "Enter",
        ));
        surface.dispatch_events(batch2.as_validated());
        assert_eq!(pressed.get(), 1, "interactive=true must re-enable Enter callback");
    }

    // --- #3: Non-ThemeProvider already-dark + HC-dark -> Light preservation ---

    #[component]
    fn TokenSample() -> impl View {
        view! {
            Node(test_id: "tok-card", class: "bg-card") {
                Node(test_id: "tok-primary", class: "bg-primary") { Text("P") }
            }
        }
    }

    #[test]
    fn non_theme_provider_preserves_already_dark_and_hc_dark_to_light_switch() {
        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 },
        );

        // 3a: Custom dark card + clicking "Dark" (`dark: Some(true)`) preserves custom card color!
        let custom_card = ColorRgba::rgb(24, 34, 52);
        let mut ov = ThemeOverride::new();
        ov.colors[SemanticColor::Card.index()] = Some(custom_card);
        let custom_dark = ThemeValues::dark().with_override(&ov);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            ScopedTheme::new(custom_dark.clone()).children(view! { TokenSample() })
        });
        let c1 = surface.reconcile(FrameId(1)).clone();
        headless.commit(surface.store(), &c1).unwrap();
        let app_card = find_by_test_id(&surface, "tok-card").unwrap();
        let expected_card_bg = headless.effective_visual(surface.store(), app_card).background;

        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(app_card.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings {
                    dark: Some(true),
                    ..ComponentPageSurroundings::default()
                },
                meta: None,
            })
            .unwrap();
        let c2 = surface.reconcile(FrameId(2)).clone();
        headless.commit(surface.store(), &c2).unwrap();
        let overlay = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        let prev_card = collect_descendants(&surface, overlay)
            .into_iter()
            .find(|&id| {
                surface
                    .store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == "nv-comp-page-preview::tok-card")
            })
            .unwrap();
        assert_eq!(
            headless.effective_visual(surface.store(), prev_card).background,
            expected_card_bg,
            "clicking Dark on an already-dark app must preserve its custom card color verbatim"
        );

        // 3b & 3c: HC-dark app + clicking "Light" (`dark: Some(false), high_contrast: None`)
        // preserves high contrast AND switches pale HC-dark primary to HC-light primary!
        let mut surface_hc = ReactiveSurface::new(SurfaceId::ROOT, || {
            ScopedTheme::new(ThemeValues::high_contrast_dark()).children(view! { TokenSample() })
        });
        let c3 = surface_hc.reconcile(FrameId(1)).clone();
        headless.commit(surface_hc.store(), &c3).unwrap();
        let hc_card = find_by_test_id(&surface_hc, "tok-card").unwrap();
        surface_hc
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(hc_card.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings {
                    dark: Some(false),
                    high_contrast: None,
                    ..ComponentPageSurroundings::default()
                },
                meta: None,
            })
            .unwrap();
        let c4 = surface_hc.reconcile(FrameId(2)).clone();
        headless.commit(surface_hc.store(), &c4).unwrap();
        let ov_hc = find_by_test_id(&surface_hc, "nv-comp-page-overlay").unwrap();
        let prev_prim = collect_descendants(&surface_hc, ov_hc)
            .into_iter()
            .find(|&id| {
                surface_hc
                    .store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == "nv-comp-page-preview::tok-primary")
            })
            .unwrap();
        let hc_light_prim = ThemeValues::high_contrast_light().color(SemanticColor::Primary);
        let actual_prim = headless.effective_visual(surface_hc.store(), prev_prim).background;
        assert_eq!(
            actual_prim,
            hc_light_prim,
            "HC-dark switched to Light must preserve HC and use HC-light primary (not pale dark primary)"
        );
    }

    // --- #5: Per-cell panic containment ---

    #[component]
    fn PanickingCompactCard(variant: MetricCardVariant) -> impl View {
        if variant == MetricCardVariant::Compact {
            panic!("boom compact");
        }
        view! { Node(test_id: "safe-card") { Text("OK") } }
    }

    #[test]
    fn per_cell_panic_containment_renders_error_card_without_crashing_overlay() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            view! { PanickingCompactCard(variant: MetricCardVariant::Default) }
        });
        surface.reconcile(FrameId(1));
        let app_node = find_by_test_id(&surface, "safe-card").unwrap();
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(app_node.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(2));

        let default_cell = find_by_test_id(&surface, "nv-comp-page-variant-Default").unwrap();
        let compact_cell = find_by_test_id(&surface, "nv-comp-page-variant-Compact").unwrap();
        assert!(subtree_has_text(&surface, default_cell, "OK"));
        assert!(subtree_has_test_id(&surface, compact_cell, "nv-comp-page-cell-error"));
        assert!(subtree_has_text(&surface, compact_cell, "Render panic: boom compact"));
    }

    // --- H3: Per-cell ErrorContext isolates Show/effect panics from the live app's ErrorBoundary ---

    #[component]
    fn ShowPanickingCard(variant: MetricCardVariant, arm: LocalSignal<bool>) -> impl View {
        Node::new()
            .test_id("show-panic-card")
            .child(Show::new(
                move || arm.get(),
                move || {
                    if variant == MetricCardVariant::Compact {
                        panic!("boom inside show compact");
                    }
                    view! { Node { Text("ShowOK") } }
                },
            ))
    }

    #[test]
    fn per_cell_error_context_isolates_show_panic_from_app_error_boundary() {
        let arm_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
        let arm_init = Rc::clone(&arm_slot);
        let app_boundary_tripped = Rc::new(Cell::new(false));
        let app_trip_c = Rc::clone(&app_boundary_tripped);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let arm = LocalSignal::new(false);
            arm_init.set(Some(arm));
            let trip_flag = Rc::clone(&app_trip_c);
            nativeview_view::ErrorBoundary::new(
                move || {
                    Node::new()
                        .test_id("live-app-shell")
                        .child(view! { ShowPanickingCard(variant: MetricCardVariant::Default, arm: arm) })
                },
                move |report, _reset| {
                    trip_flag.set(true);
                    Node::new()
                        .test_id("app-error-fallback")
                        .child(Text(format!("APP BOUNDARY: {}", report.message)))
                },
            )
        });
        surface.reconcile(FrameId(1));

        let card = find_by_test_id(&surface, "show-panic-card").unwrap();
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(card.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(2));

        // Flip `arm = true` AFTER mount so `Show` mounts and panics in the Compact variant cell!
        surface.run_in_runtime(|| arm_slot.get().unwrap().set(true));
        surface.reconcile(FrameId(3));

        // (a) Live app stays completely intact; app's ErrorBoundary is NOT triggered!
        assert!(
            !app_boundary_tripped.get(),
            "H3: preview cell Show panic must NOT trigger the live app's ErrorBoundary"
        );
        assert!(find_by_test_id(&surface, "app-error-fallback").is_none());
        assert!(find_by_test_id(&surface, "live-app-shell").is_some());
        // (b) Component Page overlay stays open!
        assert!(find_by_test_id(&surface, "nv-comp-page-overlay").is_some());
        // (c) Compact cell renders its error card while Default cell renders ShowOK cleanly!
        let default_cell = find_by_test_id(&surface, "nv-comp-page-variant-Default").unwrap();
        let compact_cell = find_by_test_id(&surface, "nv-comp-page-variant-Compact").unwrap();
        assert!(subtree_has_text(&surface, default_cell, "ShowOK"));
        assert!(subtree_has_test_id(&surface, compact_cell, "nv-comp-page-cell-error"));
        assert!(subtree_has_text(&surface, compact_cell, "Render panic: boom inside show compact"));
    }

    // --- #7: Forced pseudo-state survives component's own reactive signal update ---

    #[component]
    fn ReactiveHoverChip(urgent: LocalSignal<bool>) -> impl View {
        let cls = move || {
            if urgent.get() {
                tw!("bg-destructive hover:bg-primary text-foreground px-3 py-1")
            } else {
                tw!("bg-card hover:bg-primary text-foreground px-3 py-1")
            }
        };
        view! {
            Node(test_id: "reactive-hover-chip", class: cls) { Text("Chip") }
        }
    }

    #[test]
    fn forced_pseudo_state_survives_component_own_signal_updates() {
        let urgent_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
        let u_init = Rc::clone(&urgent_slot);
        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 },
        );
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let sig = LocalSignal::new(false);
            u_init.set(Some(sig));
            ScopedTheme::new(ThemeValues::light()).children(view! { ReactiveHoverChip(urgent: sig) })
        });
        let c1 = surface.reconcile(FrameId(1)).clone();
        headless.commit(surface.store(), &c1).unwrap();
        let chip = find_by_test_id(&surface, "reactive-hover-chip").unwrap();
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(chip.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        let c2 = surface.reconcile(FrameId(2)).clone();
        headless.commit(surface.store(), &c2).unwrap();

        // Toggle component's own signal so its reactive class rewrites `bg-destructive`!
        surface.run_in_runtime(|| urgent_slot.get().unwrap().set(true));
        let c3 = surface.reconcile(FrameId(3)).clone();
        headless.commit(surface.store(), &c3).unwrap();

        let def_cell = find_by_test_id(&surface, "nv-comp-page-pseudo-default").unwrap();
        let hov_cell = find_by_test_id(&surface, "nv-comp-page-pseudo-hover").unwrap();
        let find_chip = |root| {
            collect_descendants(&surface, root)
                .into_iter()
                .find(|&id| {
                    surface
                        .store()
                        .try_row::<DebugId>(id)
                        .is_some_and(|d| d.test_id() == "nv-comp-page-preview::reactive-hover-chip")
                })
                .unwrap()
        };
        assert_ne!(
            headless.effective_visual(surface.store(), find_chip(def_cell)).background,
            headless.effective_visual(surface.store(), find_chip(hov_cell)).background,
            "Hover forced pseudo-state must remain distinct from Default after component signal update"
        );
    }

    // --- #8: Dynamic `Show` children mounted later inside preview stay excluded from active_uses & sanitized ---

    #[component]
    fn InnerBadge() -> impl View {
        Node::new()
            .debug_id("late-dom-id")
            .test_id("late-badge")
            .child(Text("Late"))
    }

    #[component]
    fn DynamicShowCard(show: LocalSignal<bool>) -> impl View {
        Node::new()
            .test_id("dyn-card")
            .child(Show::new(move || show.get(), || view! { InnerBadge() }))
    }

    #[test]
    fn dynamic_show_children_mounted_later_in_preview_stay_sanitized_and_uncounted() {
        let show_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
        let s_init = Rc::clone(&show_slot);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let show = LocalSignal::new(false);
            s_init.set(Some(show));
            view! { DynamicShowCard(show: show) }
        });
        surface.reconcile(FrameId(1));
        let card = find_by_test_id(&surface, "dyn-card").unwrap();
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(card.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(2));

        // Now flip `show = true` AFTER the Component Page is open!
        surface.run_in_runtime(|| show_slot.get().unwrap().set(true));
        surface.reconcile(FrameId(3));

        // 1. Only ONE raw `id == "late-dom-id"` and ONE raw `test_id == "late-badge"` (the real app's!).
        let raw_dom_ids = surface
            .store()
            .live_nodes()
            .filter(|&id| surface.store().try_row::<DebugId>(id).is_some_and(|d| d.id() == "late-dom-id"))
            .count();
        let raw_tids = surface
            .store()
            .live_nodes()
            .filter(|&id| surface.store().try_row::<DebugId>(id).is_some_and(|d| d.test_id() == "late-badge"))
            .count();
        assert_eq!(raw_dom_ids, 1, "preview Show children must have DebugId::id stripped");
        assert_eq!(raw_tids, 1, "preview Show children must have DebugId::test_id prefixed");

        // 2. Opening Component Page on `InnerBadge` reports `active_uses == 1`, NOT inflated by preview clones!
        let app_badge = find_by_test_id(&surface, "late-badge").unwrap();
        let st = surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(app_badge.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        assert_eq!(st.component.as_deref(), Some("InnerBadge"));
        assert_eq!(st.active_uses, 1, "preview Show children must not pollute active_uses");
    }

    // --- #9 & #10: Custom `"close"` event, modal Escape priority over app global handler, and Tab trap ---

    #[test]
    fn overlay_handles_custom_close_modal_escape_priority_and_tab_focus_trap() {
        let app_esc_hits = Rc::new(Cell::new(0u32));
        let esc_c = Rc::clone(&app_esc_hits);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            Node::new()
                .test_id("app-global-esc")
                .global_key_target(true)
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if cx.event().key() == "Escape" {
                        esc_c.set(esc_c.get() + 1);
                        cx.prevent_default();
                    }
                })
                .child(view! { TokenSample() })
        });
        surface.reconcile(FrameId(1));
        let card = find_by_test_id(&surface, "tok-card").unwrap();

        // Open Component Page AFTER app registered its global Escape listener.
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(card.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(2));
        let overlay = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        let btn_interactive = find_by_test_id(&surface, "nv-comp-page-interactive").unwrap();
        let btn_close = find_by_test_id(&surface, "nv-comp-page-close").unwrap();

        // H2: On native hosts (non-wasm32), overlay does NOT prevent_default() on Tab so
        // Skia/native modal `traverse_focus` handles Tab cleanly (`component_page_tab.rs` verifies
        // end-to-end `DesktopSession::handle_keyboard_input` cycling Interactive -> Close -> overlay).
        let mut tab1 = EventBatchBuf::new();
        tab1.push_key_down(KeyEventInput::new(SurfaceId::ROOT, btn_interactive, TimestampUs(1), "Tab"));
        surface.dispatch_events(tab1.as_validated());
        assert_eq!(
            surface.take_key_outcome(),
            nativeview_abi::KeyOutcome::Unconsumed,
            "native Tab must remain Unconsumed so DesktopSession's modal traverse_focus runs"
        );
        let _ = (btn_interactive, btn_close);

        // #9a: Modal Escape priority — pressing Escape closes Component Page without firing app handler!
        let mut esc_batch = EventBatchBuf::new();
        esc_batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, NodeId::NULL, TimestampUs(4), "Escape"));
        surface.dispatch_events(esc_batch.as_validated());
        surface.reconcile(FrameId(6));
        assert!(find_by_test_id(&surface, "nv-comp-page-overlay").is_none());
        assert_eq!(
            app_esc_hits.get(),
            0,
            "modal Component Page must consume Escape before earlier app-level global Escape handlers"
        );

        // #9b: Re-open and dispatch host custom `"close"` event -> closes cleanly!
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(card.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(7));
        let overlay2 = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        let mut close_ev = EventBatchBuf::new();
        close_ev.push_custom(SurfaceId::ROOT, overlay2, TimestampUs(5), "close", &[]);
        surface.dispatch_events(close_ev.as_validated());
        surface.reconcile(FrameId(8));
        assert!(
            find_by_test_id(&surface, "nv-comp-page-overlay").is_none(),
            "custom `close` event must close the Component Page overlay"
        );
        let _ = overlay;
    }

    // --- H1: Per-instance capture (distinct list rows, wrapper props, sibling unmount safety) + WrapRc ---

    #[derive(Clone)]
    struct WrapRc(Rc<String>);

    #[component]
    fn WrappedRcConsumer(wrapped: WrapRc, ok: Rc<Cell<bool>>) -> impl View {
        ok.set(Rc::try_unwrap(wrapped.0).is_ok());
        view! { Node(test_id: "wrap-rc-node") { Text("WrapRc") } }
    }

    #[component]
    fn ListRowCard(
        label: TextProp,
        variant: Prop<MetricCardVariant>,
        #[prop(default)] tag: nativeview_view::OptTextProp,
    ) -> impl View {
        let _ = (variant, tag);
        view! { Node(test_id: "list-row") { Text(label) } }
    }

    #[component]
    fn ActionWrap(label: TextProp) -> impl View {
        view! { ListRowCard(label: label, variant: MetricCardVariant::Default) }
    }

    #[test]
    fn per_instance_capture_distinguishes_list_rows_wrappers_and_survives_sibling_unmount() {
        let unwrapped_ok = Rc::new(Cell::new(false));
        let ok_c = Rc::clone(&unwrapped_ok);
        let show_row0_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
        let show_init = Rc::clone(&show_row0_slot);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let show_row0 = LocalSignal::new(true);
            show_init.set(Some(show_row0));
            let wrap = WrapRc(Rc::new("owned".to_owned()));
            let rows: Vec<AnyView> = [(0usize, "Row 0", MetricCardVariant::Default), (1, "Row 1", MetricCardVariant::Compact)]
                .into_iter()
                .map(|(idx, lbl, var)| {
                    if idx == 0 {
                        AnyView::new(Show::new(
                            move || show_row0.get(),
                            move || {
                                let row_sig = LocalSignal::new(lbl.to_owned());
                                view! {
                                    ListRowCard(
                                        label: move || row_sig.get(),
                                        variant: var,
                                    )
                                }
                            },
                        ))
                    } else {
                        AnyView::new(view! {
                            ListRowCard(
                                label: lbl,
                                variant: var,
                            )
                        })
                    }
                })
                .collect();
            Node::new()
                .child(view! { WrappedRcConsumer(wrapped: wrap, ok: ok_c) })
                .children(rows)
                .child(view! { ActionWrap(label: "Save") })
                .child(view! { ActionWrap(label: "Delete") })
        });
        surface.reconcile(FrameId(1));

        assert!(
            unwrapped_ok.get(),
            "arbitrary non-Copy user struct wrapping Rc must NOT be cloned during capture"
        );

        let find_row_with_text = |s: &ReactiveSurface, needle: &str| {
            s.store()
                .live_nodes()
                .find(|&id| {
                    s.store()
                        .try_row::<DebugId>(id)
                        .is_some_and(|d| d.test_id() == "list-row")
                        && subtree_has_text(s, id, needle)
                })
                .unwrap_or_else(|| panic!("row with text {needle}"))
        };

        // 1. List Row 1 (Compact) -> opening Row 1 shows "Row 1" and `active_case == Some(1)`!
        let row1 = find_row_with_text(&surface, "Row 1");
        let st_row1 = surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(row1.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        assert!(st_row1.repeatable);
        assert_eq!(st_row1.axes[0].active_case, Some(1), "Row 1 must report Compact active_case");
        surface.reconcile(FrameId(2));
        let ov1 = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        assert!(subtree_has_text(&surface, ov1, "Row 1"), "Row 1 page must render Row 1");
        assert!(!subtree_has_text(&surface, ov1, "Row 0"), "Row 1 page must NOT show Row 0");

        // 2. Unmount Row 0 (whose capture held a scoped LocalSignal!) while Row 1 is open, then
        // toggle Interactive -> Row 1 remounts cleanly with ZERO panics!
        surface.run_in_runtime(|| show_row0_slot.get().unwrap().set(false));
        surface.reconcile(FrameId(3));
        surface
            .component_page(&ComponentPageRequest::UpdateSurroundings(
                ComponentPageSurroundings {
                    interactive: true,
                    ..ComponentPageSurroundings::default()
                },
            ))
            .unwrap();
        surface.reconcile(FrameId(4));
        let ov1_after = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        assert!(subtree_has_text(&surface, ov1_after, "Row 1"));

        // 3. Wrapper `ActionWrap("Save")` vs `ActionWrap("Delete")` -> opening "Delete" shows "Delete"!
        let delete_row = find_row_with_text(&surface, "Delete");
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(delete_row.raw()),
                defined: None,
                stack_index: None,
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(5));
        let ov_del = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        assert!(subtree_has_text(&surface, ov_del, "Delete"), "Delete page must render Delete");
        assert!(!subtree_has_text(&surface, ov_del, "Save"), "Delete page must NOT render Save");
    }

    // --- LOW #14: Stacked same-component frames (`Wrap > Wrap`) distinguish stack_index ---

    #[component]
    fn NestedBox(tag: TextProp, children: AnyView) -> impl View {
        Node::new()
            .test_id("nested-box")
            .child(Text(tag))
            .child(children)
    }

    #[test]
    fn stacked_same_component_frames_select_distinct_frame_by_stack_index() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            view! {
                NestedBox(tag: "OUTER_TAG") {
                    NestedBox(tag: "INNER_TAG") {
                        Node(test_id: "deep-leaf") { Text("Leaf") }
                    }
                }
            }
        });
        surface.reconcile(FrameId(1));
        let leaf = find_by_test_id(&surface, "deep-leaf").unwrap();
        let stack = surface.origin_of(leaf, false).components;
        assert_eq!(stack.len(), 2);
        assert_eq!(stack[0].name, "NestedBox");
        assert_eq!(stack[1].name, "NestedBox");

        // stack_index: Some(0) -> OUTER_TAG
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(leaf.raw()),
                defined: stack[0].defined.clone(),
                stack_index: Some(0),
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(2));
        let ov0 = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        assert!(subtree_has_text(&surface, ov0, "OUTER_TAG"));
        assert!(!subtree_has_text(&surface, ov0, "INNER_TAG"));

        // stack_index: Some(1) -> INNER_TAG
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(leaf.raw()),
                defined: stack[1].defined.clone(),
                stack_index: Some(1),
                surroundings: ComponentPageSurroundings::default(),
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(3));
        let ov1 = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        assert!(subtree_has_text(&surface, ov1, "INNER_TAG"));
        assert!(!subtree_has_text(&surface, ov1, "OUTER_TAG"));
    }

    // --- H3: Two child components faulting in the same reactive flush stay isolated in cell ---

    #[component]
    fn FaultingBindingChild(boom: LocalSignal<bool>, label: &'static str) -> impl View {
        Node::new().child(Text(move || {
            if boom.get() {
                panic!("binding fault in {label}");
            }
            label.to_owned()
        }))
    }

    #[component]
    fn DualBindingFaultHost(variant: MetricCardVariant) -> impl View {
        let boom = LocalSignal::new(false);
        Node::new()
            .test_id("dual-binding-host")
            .child(
                Node::new()
                    .test_id("dual-binding-trigger")
                    .on_press(move |_| boom.set(true))
                    .child(Text(variant.as_str())),
            )
            .child(view! { FaultingBindingChild(boom: boom, label: "child-a") })
            .child(view! { FaultingBindingChild(boom: boom, label: "child-b") })
    }

    #[component]
    fn FaultingShowChild(boom: LocalSignal<bool>, label: &'static str) -> impl View {
        Show::new(move || boom.get(), move || {
            panic!("show fault in {label}");
            #[allow(unreachable_code)]
            Node::new()
        })
    }

    #[component]
    fn DualShowFaultHost(variant: MetricCardVariant) -> impl View {
        let boom = LocalSignal::new(false);
        Node::new()
            .test_id("dual-show-host")
            .child(
                Node::new()
                    .test_id("dual-show-trigger")
                    .on_press(move |_| boom.set(true))
                    .child(Text(variant.as_str())),
            )
            .child(view! { FaultingShowChild(boom: boom, label: "show-a") })
            .child(view! { FaultingShowChild(boom: boom, label: "show-b") })
    }

    #[test]
    fn two_child_components_faulting_in_same_flush_stay_isolated_in_preview_cell() {
        for (case_name, use_show) in [("binding", false), ("show", true)] {
            let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
                nativeview_view::ErrorBoundary::new(
                    move || {
                        if use_show {
                            AnyView::new(view! { DualShowFaultHost(variant: MetricCardVariant::Default) })
                        } else {
                            AnyView::new(view! { DualBindingFaultHost(variant: MetricCardVariant::Default) })
                        }
                    },
                    |_err, _reset| Node::new().test_id("app-error-fallback").child(Text("APP CRASHED")),
                )
            });
            surface.reconcile(FrameId(1));

            let host_tid = if use_show { "dual-show-host" } else { "dual-binding-host" };
            let trig_tid = if use_show {
                "nv-comp-page-preview::dual-show-trigger"
            } else {
                "nv-comp-page-preview::dual-binding-trigger"
            };
            let host = find_by_test_id(&surface, host_tid).unwrap();
            surface
                .component_page(&ComponentPageRequest::Open {
                    node_id: Some(host.raw()),
                    defined: None,
                    stack_index: None,
                    surroundings: ComponentPageSurroundings {
                        interactive: true,
                        ..ComponentPageSurroundings::default()
                    },
                    meta: None,
                })
                .unwrap();
            surface.reconcile(FrameId(2));

            let compact_cell = find_by_test_id(&surface, "nv-comp-page-variant-Compact").unwrap();
            let trigger = collect_descendants(&surface, compact_cell)
                .into_iter()
                .find(|&id| {
                    surface
                        .store()
                        .try_row::<DebugId>(id)
                        .is_some_and(|d| d.test_id() == trig_tid)
                })
                .expect("preview trigger button");

            // Clicking the preview button flips `boom` inside ONLY the Compact cell, causing BOTH
            // child components to panic in the SAME reactive flush!
            let mut batch = EventBatchBuf::new();
            batch.push_press(SurfaceId::ROOT, trigger, TimestampUs(10), 0.0, 0.0);
            surface.dispatch_events(batch.as_validated());
            surface.reconcile(FrameId(3));

            assert!(
                find_by_test_id(&surface, "app-error-fallback").is_none(),
                "case `{case_name}`: second child fault must NOT escape to app ErrorBoundary"
            );
            assert!(
                find_by_test_id(&surface, "nv-comp-page-overlay").is_some(),
                "case `{case_name}`: Component Page overlay must remain open"
            );
            assert!(
                subtree_has_test_id(&surface, compact_cell, "nv-comp-page-cell-error"),
                "case `{case_name}`: Compact cell must show inline error card"
            );
            let default_cell = find_by_test_id(&surface, "nv-comp-page-variant-Default").unwrap();
            assert!(
                !subtree_has_test_id(&surface, default_cell, "nv-comp-page-cell-error"),
                "case `{case_name}`: healthy Default cell must stay unaffected"
            );
        }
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
