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

    use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
    use nativeview_codec::NvEncode;
    use nativeview_engine::devtools::{
        ComponentAxisMeta, ComponentInfo, ComponentPageRequest, ComponentPageSurroundings,
        ComponentPropInfo, ComponentRecipeInfo,
    };
    use nativeview_interop::traits::{use_trait, ColorScheme, HighContrast, TextScale};
    use nativeview_reactive::{provide_context, try_use_context};
    use nativeview_store::NodeId;
    use nativeview_style::recipe;
    use nativeview_style_live::{class_program, Code, Edit};
    use nativeview_tables::tables::{DebugId, Interaction, Layout, TextContent, Visual};
    use nativeview_view::{
        component, view, AnyView, IntoAnyView, ReactiveSurface, Text, TextProp, View,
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
        assert_eq!(status.axes[0].active_case, 1); // Compact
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

        // 3. Variants row (2 cases: Default + Compact), Secondary axis row (2 cases: false + true,
        //    NOT a 2x2 cross-product!), Forced pseudo-states row (5 cases) => 2 + 2 + 5 = 9 preview
        //    instances + 2 app instances = 11 total `metric-root` nodes!
        assert_eq!(
            count_nodes_with_test_id(&surface, "metric-root"),
            11,
            "expected 2 app uses + 2 variants + 2 secondary axis + 5 pseudo states"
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
                        .is_some_and(|d| d.test_id() == "metric-root")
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

        // 6. Surroundings update causes ZERO remounts!
        let mounts_before_surroundings = mounts.get();
        let updated = surface
            .component_page(&ComponentPageRequest::UpdateSurroundings(
                ComponentPageSurroundings {
                    dark: true,
                    high_contrast: true,
                    text_scale: 1.5,
                    preview_width: 390.0,
                },
            ))
            .expect("update surroundings");
        assert!(updated.surroundings.dark);
        assert!(updated.surroundings.high_contrast);
        assert!((updated.surroundings.text_scale - 1.5).abs() < 1e-4);
        surface.reconcile(FrameId(3));
        assert_eq!(
            mounts.get(),
            mounts_before_surroundings,
            "surroundings changes must NEVER remount the Component Page or its component instances"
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
                    format!("dark={dark} hc={hc} scale={scale:.2}")
                })
            }
        }
    }

    #[test]
    fn surroundings_update_drives_trait_scope_reactively() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            view! { TraitProbe() }
        });
        surface.reconcile(FrameId(1));
        let probe = find_by_test_id(&surface, "trait-probe").unwrap();
        surface
            .component_page(&ComponentPageRequest::Open {
                node_id: Some(probe.raw()),
                defined: None,
                surroundings: ComponentPageSurroundings {
                    dark: false,
                    high_contrast: false,
                    text_scale: 1.0,
                    preview_width: 960.0,
                },
                meta: None,
            })
            .unwrap();
        surface.reconcile(FrameId(2));
        let overlay = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
        assert!(subtree_has_text(&surface, overlay, "dark=false hc=false scale=1.00"));

        surface
            .component_page(&ComponentPageRequest::UpdateSurroundings(
                ComponentPageSurroundings {
                    dark: true,
                    high_contrast: true,
                    text_scale: 1.75,
                    preview_width: 390.0,
                },
            ))
            .unwrap();
        surface.reconcile(FrameId(3));
        assert!(subtree_has_text(&surface, overlay, "dark=true hc=true scale=1.75"));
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
