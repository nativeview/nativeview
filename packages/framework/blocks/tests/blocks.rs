//! Integration and `CountingAlloc` zero-allocation tests covering all 20 compiled items in
//! `nativeview-blocks` (`blocks`, `hooks`, `themes`, `effects`).

use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_blocks::blocks::{
    format_see_all_features, partition_features, resolve_active_cycle, AiChatThread, AuthCard,
    BillingCycle, ChatMessage, CommandDialog, CommandEntry, DashboardMetric, DashboardShell,
    DataTableRow, DataTableView, FileDropzone, PricingCard, PricingFeature, SettingsPanel,
    SidebarShell,
};
use nativeview_blocks::effects::{
    format_ticker_value, AnimatedTabsPill, BentoGrid, BentoTile, Marquee, MarqueeController,
    NumberTicker, NumberTickerSpring, PillTab, ShimmerButton, SpotlightCard,
};
use nativeview_blocks::hooks::{
    use_debounce, use_media_query, use_media_query_for_width, use_prefers_reduced_motion,
    use_size_class, DebouncedState, MediaBreakpoint,
};
use nativeview_blocks::themes::{
    emerald_preset_code, rose_preset_code, shadcn_zinc_preset_code, EmeraldThemeProvider,
    RoseThemeProvider, ShadcnZincThemeProvider,
};
use nativeview_motion::SpringSpec;
use nativeview_reactive::{Callback, LocalSignal, ReactiveRuntime};
use nativeview_tables::tables::{
    Accessibility, AriaLive, AriaRelations, AriaRole, AriaTriState, Interaction, TextContent,
};
use nativeview_tables::TestIdExt;
use nativeview_test_support::measure_allocs;
use nativeview_ui::{ButtonVariant, Theme, ThemeProvider};
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, ScopedTheme, Text};

nativeview_test_support::install_counting_allocator!();

fn assert_mounts(f: impl Fn() -> AnyView + 'static) {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(f())
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("surface commit succeeds");
    assert!(surface.store().live_nodes().count() > 0);
}

/// Whoever sends a message goes on with the next one: the keyboard stays on the screen.
#[test]
fn sending_a_chat_message_leaves_the_focus_in_the_field() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        AnyView::new(AiChatThread::builder().messages(Vec::<ChatMessage>::new()).build())
    });
    surface
        .commit_to(FrameId(1), &mut HeadlessBackend::new())
        .expect("surface commit succeeds");
    let send = surface.store().get_by_test_id("ai-chat-send").expect("the button");
    assert!(surface.store().row::<Interaction>(send).keep_focus_on_press());
}

#[test]
fn all_nine_starter_blocks_mount_cleanly_over_real_nativeview_ui() {
    assert_mounts(|| AnyView::new(AuthCard::builder().build()));
    assert_mounts(|| {
        AnyView::new(
            SidebarShell::builder()
                .sidebar(AnyView::new(Text("Nav")))
                .content(AnyView::new(Text("Main")))
                .build(),
        )
    });
    assert_mounts(|| AnyView::new(SettingsPanel::builder().build()));
    assert_mounts(|| {
        AnyView::new(
            DashboardShell::builder()
                .title("Overview".to_owned())
                .metrics(vec![DashboardMetric {
                    label: "Active".to_owned(),
                    value: "1,284".to_owned(),
                    delta: "+12%".to_owned(),
                }])
                .sidebar(AnyView::new(Text("Nav")))
                .body(AnyView::new(Text("Body")))
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            DataTableView::builder()
                .title("Services".to_owned())
                .rows(vec![DataTableRow {
                    id: "api".to_owned(),
                    name: "API".to_owned(),
                    status: "Healthy".to_owned(),
                    metric: "12 ms".to_owned(),
                }])
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            AiChatThread::builder()
                .messages(vec![ChatMessage {
                    role: "assistant".to_owned(),
                    text: "Hello!".to_owned(),
                }])
                .build(),
        )
    });
    assert_mounts(|| AnyView::new(FileDropzone::builder().build()));
    assert_mounts(|| {
        AnyView::new(
            CommandDialog::builder()
                .entries(vec![CommandEntry {
                    id: "open".to_owned(),
                    label: "Open file".to_owned(),
                    shortcut: "⌘O".to_owned(),
                }])
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            PricingCard::builder()
                .title("Pro")
                .audience("For teams of 2 to 10 people")
                .cycles(vec![
                    BillingCycle::new("monthly", "Monthly", 24.0, "per month", "$24 billed monthly, tax included"),
                    BillingCycle::new("yearly", "Yearly", 19.0, "per month", "$228 billed once a year, tax included")
                        .savings_badge("Save $60"),
                ])
                .default_cycle("yearly")
                .features(vec![
                    "Unlimited projects".into(),
                    "Shared library".into(),
                    "Version history".into(),
                    "Priority support".into(),
                    "Custom domains".into(),
                ])
                .cta_label("Start 14-day free trial")
                .reassurance("No card needed. Cancel anytime.")
                .build(),
        )
    });
}

#[test]
fn all_themes_and_effects_mount_cleanly_over_real_nativeview_ui() {
    assert_eq!(shadcn_zinc_preset_code().radius_px, 6);
    assert_eq!(rose_preset_code().radius_px, 8);
    assert_eq!(emerald_preset_code().radius_px, 8);

    assert_mounts(|| {
        AnyView::new(
            ShadcnZincThemeProvider::builder()
                .children(AnyView::new(Text("Zinc")))
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            RoseThemeProvider::builder()
                .children(AnyView::new(Text("Rose")))
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            EmeraldThemeProvider::builder()
                .children(AnyView::new(Text("Emerald")))
                .build(),
        )
    });

    assert_mounts(|| AnyView::new(NumberTicker::builder().target(42.0).build()));
    assert_mounts(|| {
        AnyView::new(
            AnimatedTabsPill::builder()
                .default_value("one")
                .triggers(vec![
                    PillTab::new("one", "One"),
                    PillTab::new("two", "Two").badge("New"),
                ])
                .panels(vec![
                    ("one".to_owned(), ChildrenFn::new(|| AnyView::new(Text("Panel 1")))),
                    ("two".to_owned(), ChildrenFn::new(|| AnyView::new(Text("Panel 2")))),
                ])
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            Marquee::builder()
                .children(ChildrenFn::new(|| {
                    AnyView::new((Text("Item A"), Text("Item B")))
                }))
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            BentoGrid::builder()
                .tiles(vec![AnyView::new(
                    BentoTile::builder()
                        .title("Latency".to_owned())
                        .description("P99 under 2 ms".to_owned())
                        .col_span(2)
                        .build(),
                )])
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            ShimmerButton::builder()
                .children(AnyView::new(Text("Deploy")))
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            SpotlightCard::builder()
                .children(AnyView::new(Node::new().child(Text("Spotlight"))))
                .build(),
        )
    });
}

#[test]
fn hooks_and_controllers_satisfy_copy_and_zero_allocation_contracts() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<DebouncedState<u32>>();
    assert_copy::<MarqueeController>();

    let (_, probe) = measure_allocs(|| black_box(Box::new(1u8)));
    assert!(probe.allocs >= 1, "CountingAlloc positive control");

    // Pure spring step + breakpoint matching allocate 0 bytes.
    let mut spring = NumberTickerSpring::new(0.0, SpringSpec::snappy());
    spring.retarget(250.0);
    let (_, spring_stats) = measure_allocs(|| {
        for _ in 0..120 {
            black_box(spring.step(1.0 / 120.0, false));
        }
        black_box(MediaBreakpoint::Xl.matches(1280.0))
    });
    assert_eq!(spring_stats.allocs, 0, "spring stepping must allocate 0 bytes");

    let rt = ReactiveRuntime::new();
    let _guard = rt.enter();
    let debounced = use_debounce(0u32, 200);
    let width = LocalSignal::new(1024.0f32);
    let marquee = MarqueeController::new(60.0);
    marquee.set_measured_width(500.0);
    let _ = use_size_class();
    let _ = use_prefers_reduced_motion();
    let _ = use_media_query(MediaBreakpoint::Md);
    // Warm up runtime devtools/flush scratch buffers across all 5 signals before steady-state measurement.
    debounced.push(2, 0);
    assert!(debounced.flush_if_ready(200));
    debounced.push(0, 0);
    assert!(debounced.flush_if_ready(200));
    marquee.advance(0.05, false);
    marquee.reset();
    rt.flush();

    let (_, hook_stats) = measure_allocs(|| {
        debounced.push(1, 100);
        assert!(!debounced.flush_if_ready(250));
        assert!(debounced.flush_if_ready(300));
        assert_eq!(debounced.value(), 1);
        assert!(use_media_query_for_width(width, MediaBreakpoint::Xl));
        marquee.advance(0.1, false);
        assert!(marquee.offset_px() > 0.0);
        let _ = black_box(marquee.translate_x(false, false, false));
        let _ = black_box(marquee.translate_x(true, false, false));
    });
    assert_eq!(hook_stats.allocs, 0, "steady-state hook/controller ticks must allocate 0 bytes");
    drop(_guard);
}

#[test]
fn marquee_and_number_ticker_caller_driven_ticks_advance_once_without_cycle_amplification() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_tables::tables::{TextContent, Transform};

    // 1. Marquee: one 10 ms tick at 48 px/s must translate by exactly -0.48 px (NOT 16x = -7.68 px).
    let marquee_dt_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));
    let marquee_dt_cap = Rc::clone(&marquee_dt_slot);
    let mut marquee_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let local_dt = LocalSignal::new(0.0f32);
        marquee_dt_cap.set(Some(local_dt));
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                Marquee::builder()
                    .speed_px_per_sec(48.0)
                    .tick_dt_s(Some(local_dt))
                    .children(ChildrenFn::new(|| AnyView::new(Text("Item A"))))
                    .build(),
            ))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    marquee_surface
        .commit_to(FrameId(1), &mut headless)
        .expect("initial marquee commit");
    let marquee_dt = marquee_dt_slot.get().expect("marquee local_dt initialized");
    marquee_surface.runtime().run(|| {
        marquee_dt.set(0.01);
    });
    marquee_surface
        .commit_to(FrameId(2), &mut headless)
        .expect("ticked marquee commit");

    let track_node = marquee_surface
        .store()
        .live_nodes()
        .find(|&id| {
            marquee_surface
                .store()
                .try_row::<Transform>(id)
                .is_some_and(|t| t.translate_x().abs() > 1e-4)
        })
        .expect("marquee track node with non-zero translate_x");
    let tx = marquee_surface
        .store()
        .try_row::<Transform>(track_node)
        .expect("transform row")
        .translate_x();
    assert!(
        (tx - (-0.48)).abs() < 1e-3,
        "10 ms tick at 48 px/s must advance once to -0.48 px (not 16x cycle-amplified), got {tx}"
    );

    // 2. NumberTicker: target 0 -> 100 driven by ten 1 ms ticks must advance smoothly to ~2
    //    (strictly in (0.5, 10.0), not 16x amplified).
    let target_slot: Rc<Cell<Option<LocalSignal<f64>>>> = Rc::new(Cell::new(None));
    let dt_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));
    let target_cap = Rc::clone(&target_slot);
    let dt_cap = Rc::clone(&dt_slot);
    let mut ticker_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let local_target = LocalSignal::new(0.0f64);
        let local_dt = LocalSignal::new(0.0f32);
        target_cap.set(Some(local_target));
        dt_cap.set(Some(local_dt));
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                NumberTicker::builder()
                    .target(move || local_target.get())
                    .decimals(2)
                    .tick_dt_s(Some(local_dt))
                    .build(),
            ))
            .build()
    });
    let mut headless_t = HeadlessBackend::new();
    ticker_surface
        .commit_to(FrameId(1), &mut headless_t)
        .expect("initial ticker commit");
    let local_target = target_slot.get().expect("ticker target initialized");
    let local_dt = dt_slot.get().expect("ticker dt initialized");
    ticker_surface.runtime().run(|| {
        local_target.set(100.0);
    });
    ticker_surface
        .commit_to(FrameId(2), &mut headless_t)
        .expect("retarget commit");

    for step in 0..10u64 {
        // Alternate tiny delta so Signal::set always notifies even if values were identical.
        ticker_surface.runtime().run(|| {
            local_dt.set(0.001 + (step as f32) * 1e-7);
        });
        ticker_surface
            .commit_to(FrameId(3 + step), &mut headless_t)
            .expect("ticker step commit");
    }

    let displayed: f64 = ticker_surface
        .store()
        .live_nodes()
        .find_map(|id| {
            ticker_surface
                .store()
                .try_row::<TextContent>(id)
                .and_then(|t| t.text().parse::<f64>().ok())
        })
        .expect("displayed number ticker text");
    assert!(
        displayed > 0.5 && displayed < 10.0,
        "0->100 after ten 1 ms ticks should be ~2 (not 16x amplified), got {displayed}"
    );
}

fn collect_all_texts(surface: &ReactiveSurface) -> Vec<String> {
    surface
        .store()
        .live_nodes()
        .filter_map(|id| {
            surface
                .store()
                .try_row::<TextContent>(id)
                .map(|t| t.text().to_owned())
        })
        .collect()
}

fn pro_pricing_cycles() -> Vec<BillingCycle> {
    vec![
        BillingCycle::new(
            "monthly",
            "Monthly",
            24.0,
            "per month",
            "$24 billed monthly, tax included",
        ),
        BillingCycle::new(
            "yearly",
            "Yearly",
            19.0,
            "per month",
            "$228 billed once a year, tax included",
        )
        .savings_badge("Save $60"),
    ]
}

fn pro_pricing_features() -> Vec<PricingFeature> {
    vec![
        "Unlimited projects".into(),
        "Shared library".into(),
        "Version history".into(),
        "Priority support".into(),
        "Team workspace".into(),
        "API access".into(),
        "SSO login".into(),
        "Custom domains".into(),
        "50 GB storage".into(),
        "Audit logs".into(),
    ]
}

fn press_node(surface: &mut ReactiveSurface, node: nativeview_abi::NodeId, ts_us: u64) {
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, node, TimestampUs(ts_us), 4.0, 4.0);
    surface.dispatch_events(batch.as_validated());
}

fn find_tab_with_text(surface: &ReactiveSurface, label: &str) -> nativeview_abi::NodeId {
    let store = surface.store();
    let text_node = store
        .live_nodes()
        .find(|&id| {
            store
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == label)
        })
        .expect("tab text node");
    let mut cur = Some(text_node);
    while let Some(id) = cur {
        if store
            .try_row::<Accessibility>(id)
            .and_then(|a| a.role())
            == Some(AriaRole::Tab)
        {
            return id;
        }
        cur = store.parent(id);
    }
    panic!("no enclosing AriaRole::Tab for label `{label}`");
}

#[test]
fn pricing_card_interactive_billing_toggle_progressive_disclosure_and_a11y() {
    let selected_cycles: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let selected_cap = Rc::clone(&selected_cycles);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        // Reduced motion snaps NumberTicker immediately so we assert exact settled price figures.
        let mut env = nativeview_style::StyleEnv::default();
        env.reduced_motion = true;
        let on_sel = Rc::clone(&selected_cap);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ScopedTheme::with_env(env)
                    .children(AnyView::new(
                        PricingCard::builder()
                            .test_id("pro-plan")
                            .title("Pro")
                            .audience("For teams of 2 to 10 people")
                            .cycles(vec![
                                BillingCycle::new(
                                    "monthly",
                                    "Monthly",
                                    24.0,
                                    "per month",
                                    "$24 billed monthly, tax included",
                                ),
                                BillingCycle::new(
                                    "yearly",
                                    "Yearly",
                                    19.5,
                                    "per month",
                                    "$234 billed once a year, tax included",
                                )
                                .decimals(2)
                                .savings_badge("Save $54"),
                            ])
                            .default_cycle("yearly")
                            .features(pro_pricing_features())
                            .visible_features(4)
                            .cta_label("Start 14-day free trial")
                            .reassurance("No card needed. Cancel anytime.")
                            .on_select(Callback::new(move |cycle: String| {
                                on_sel.borrow_mut().push(cycle);
                            }))
                            .build(),
                    ))
                    .build(),
            ))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("initial pricing commit");

    // 1. Initial state: Yearly selected ($19.50 with per-cycle decimals=2), top 4 features shown.
    let texts = collect_all_texts(&surface);
    assert!(texts.iter().any(|t| t == "Pro"));
    assert!(texts.iter().any(|t| t == "For teams of 2 to 10 people"));
    assert!(texts.iter().any(|t| t == "Save $54"));
    assert!(texts.iter().any(|t| t == "19.50"));
    assert!(texts.iter().any(|t| t == "$234 billed once a year, tax included"));
    assert!(texts.iter().any(|t| t == "Unlimited projects"));
    assert!(texts.iter().any(|t| t == "Priority support"));
    assert!(
        !texts.iter().any(|t| t == "Audit logs"),
        "overflow features must stay hidden until expanded"
    );
    assert!(texts.iter().any(|t| t == "See all 10 features"));
    assert!(texts.iter().any(|t| t == "No card needed. Cancel anytime."));

    // Panel-less AnimatedTabsPill omits dangling `aria-controls` on TabTriggers, and only the
    // dedicated non-animated live announcer carries `aria-live="polite"`.
    let mut polite_count = 0usize;
    for id in surface.store().live_nodes() {
        if let Some(a11y) = surface.store().try_row::<Accessibility>(id) {
            if a11y.role() == Some(AriaRole::Tab) {
                let rel_id = a11y.relations();
                let controls = if rel_id.is_none() {
                    ""
                } else {
                    surface
                        .store()
                        .resource::<AriaRelations>(rel_id)
                        .map_or("", |r| r.controls())
                };
                assert!(
                    controls.is_empty(),
                    "panel-less AnimatedTabsPill tab must not emit dangling aria-controls, got `{controls}`"
                );
            }
            if a11y.live() == Some(AriaLive::Polite) {
                polite_count += 1;
                let txt = surface
                    .store()
                    .try_row::<TextContent>(id)
                    .map(|t| t.text().to_owned());
                assert_eq!(
                    txt.as_deref(),
                    Some("$19.50 per month, $234 billed once a year, tax included"),
                    "aria-live must live on dedicated settled announcer, not ticking NumberTicker"
                );
            }
        }
    }
    assert_eq!(polite_count, 1, "expected exactly one polite live announcer");

    // CTA is linked via aria-describedby to the cancellation reassurance caption.
    let cta = surface.store().find_by_test_id("pro-plan-cta").expect("cta node");
    let cta_a11y = surface
        .store()
        .try_row::<Accessibility>(cta)
        .expect("cta accessibility");
    let cta_rels = surface
        .store()
        .resource::<AriaRelations>(cta_a11y.relations())
        .expect("cta aria relations");
    assert_eq!(cta_rels.described_by(), "pro-plan-reassurance");

    // Pressing CTA while Yearly is active emits `"yearly"`.
    press_node(&mut surface, cta, 16_000);
    surface.commit_to(FrameId(2), &mut headless).expect("post-cta commit");
    assert_eq!(selected_cycles.borrow().as_slice(), &["yearly"]);

    // 2. Toggle billing cycle to Monthly via TabTrigger press: numeric price updates to `"24"`
    //    (decimals=0, proving per-cycle reactive decimals and reduced-motion snap).
    let monthly_tab = find_tab_with_text(&surface, "Monthly");
    press_node(&mut surface, monthly_tab, 32_000);
    surface
        .commit_to(FrameId(3), &mut headless)
        .expect("post-monthly commit");

    let monthly_texts = collect_all_texts(&surface);
    assert!(
        monthly_texts.iter().any(|t| t == "24"),
        "expected monthly price '24' with decimals=0, got: {monthly_texts:?}"
    );
    assert!(
        monthly_texts
            .iter()
            .any(|t| t == "$24 billed monthly, tax included"),
        "expected monthly billing summary, got: {monthly_texts:?}"
    );
    press_node(&mut surface, cta, 48_000);
    surface
        .commit_to(FrameId(4), &mut headless)
        .expect("post-cta monthly commit");
    assert_eq!(selected_cycles.borrow().as_slice(), &["yearly", "monthly"]);

    // 3. Expand progressive feature disclosure via Collapsible(End) trigger.
    let disclosure_trigger = surface
        .store()
        .find_by_test_id("pro-plan-features-disclosure-trigger")
        .expect("disclosure trigger");
    assert_eq!(
        surface
            .store()
            .try_row::<Accessibility>(disclosure_trigger)
            .and_then(|a| a.expanded()),
        Some(AriaTriState::False)
    );
    press_node(&mut surface, disclosure_trigger, 64_000);
    surface
        .commit_to(FrameId(5), &mut headless)
        .expect("expanded commit");

    let expanded_texts = collect_all_texts(&surface);
    assert!(expanded_texts.iter().any(|t| t == "Audit logs"));
    assert!(expanded_texts.iter().any(|t| t == "SSO login"));
    assert!(expanded_texts.iter().any(|t| t == "Show fewer features"));
    assert_eq!(
        surface
            .store()
            .try_row::<Accessibility>(disclosure_trigger)
            .and_then(|a| a.expanded()),
        Some(AriaTriState::True)
    );

    // CollapsibleTriggerPlacement::End puts revealed content BEFORE trigger in child order.
    let disclosure_root = surface
        .store()
        .find_by_test_id("pro-plan-features-disclosure")
        .expect("disclosure root");
    let disclosure_content = surface
        .store()
        .find_by_test_id("pro-plan-features-disclosure-content")
        .expect("disclosure content");
    assert_eq!(
        surface.store().children(disclosure_root),
        &[disclosure_content, disclosure_trigger]
    );

    // Collapse back to top 4 features.
    press_node(&mut surface, disclosure_trigger, 80_000);
    surface
        .commit_to(FrameId(6), &mut headless)
        .expect("collapsed commit");
    let collapsed_texts = collect_all_texts(&surface);
    assert!(!collapsed_texts.iter().any(|t| t == "Audit logs"));
    assert!(collapsed_texts.iter().any(|t| t == "See all 10 features"));
}

#[test]
fn pricing_card_edge_cases_and_shared_multi_tier_cycle_sync() {
    // Shared controlled billing cycle driving two cards with `show_cycle_selector: false`.
    let shared_slot: Rc<Cell<Option<LocalSignal<String>>>> = Rc::new(Cell::new(None));
    let shared_cap = Rc::clone(&shared_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cycle = LocalSignal::new("monthly".to_owned());
        shared_cap.set(Some(cycle));
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                Node::new()
                    .child(
                        PricingCard::builder()
                            .test_id("starter")
                            .title("Starter")
                            .audience("For solo builders")
                            .cycles(vec![
                                BillingCycle::new("monthly", "Monthly", 9.0, "per month", "$9 billed monthly"),
                                BillingCycle::new("yearly", "Yearly", 7.0, "per month", "$84 billed yearly"),
                            ])
                            .selected_cycle(move || cycle.get())
                            .show_cycle_selector(false)
                            .features(vec![
                                PricingFeature::included("3 projects"),
                                PricingFeature::excluded("SSO login"),
                            ])
                            .cta_label("Get started free")
                            .cta_variant(ButtonVariant::Outline)
                            .build(),
                    )
                    .child(
                        PricingCard::builder()
                            .test_id("enterprise")
                            .title("Enterprise")
                            .audience("For large organizations")
                            .badge("Custom SLA")
                            .featured(true)
                            .cycles(vec![BillingCycle::custom(
                                "custom",
                                "Annual contract",
                                "Custom",
                                "Volume pricing with dedicated support",
                            )])
                            .features(Vec::new())
                            .cta_label("Talk to sales")
                            .build(),
                    )
                    .child(
                        // Empty cycles & visible_features = 0 must never panic.
                        PricingCard::builder()
                            .test_id("empty-plan")
                            .title("Waitlist")
                            .audience("Early access")
                            .cycles(Vec::new())
                            .features(vec!["Early invite".into()])
                            .visible_features(0)
                            .cta_label("Join waitlist")
                            .build(),
                    ),
            ))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("multi-tier commit");

    // Starter hides selector (show_cycle_selector: false) and hides disclosure (2 <= 4 features).
    assert!(surface.store().find_by_test_id("starter-billing-cycle").is_none());
    assert!(surface
        .store()
        .find_by_test_id("starter-features-disclosure")
        .is_none());
    // Enterprise renders custom price cleanly and hides single-cycle selector.
    assert!(surface
        .store()
        .find_by_test_id("enterprise-billing-cycle")
        .is_none());
    let texts = collect_all_texts(&surface);
    assert!(texts.iter().any(|t| t == "$9 billed monthly"));
    assert!(texts.iter().any(|t| t == "Custom"));
    assert!(texts.iter().any(|t| t == "See 1 feature"));

    // Switching shared signal updates controlled card reactively.
    let sig = shared_slot.get().expect("shared cycle signal");
    surface.runtime().run(|| sig.set("yearly".to_owned()));
    surface
        .commit_to(FrameId(2), &mut headless)
        .expect("yearly switch commit");
    let updated_texts = collect_all_texts(&surface);
    assert!(updated_texts.iter().any(|t| t == "$84 billed yearly"));
}

#[test]
fn invalid_controlled_tab_value_stays_keyboard_reachable_and_nan_ticker_recovers() {
    // 1. Invalid controlled value on AnimatedTabsPill / PricingCard falls back to tab 0 so
    //    roving focus keeps tabIndex=0 and aria-selected=true.
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let mut env = nativeview_style::StyleEnv::default();
        env.is_rtl = true;
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ScopedTheme::with_env(env)
                    .children(AnyView::new(
                        PricingCard::builder()
                            .test_id("rtl-plan")
                            .title("Pro")
                            .audience("For teams")
                            .cycles(pro_pricing_cycles())
                            .selected_cycle("nonexistent-cycle".to_owned())
                            .features(vec!["Fast".into(), "Reliable".into()])
                            .visible_features(1)
                            .cta_label("Start trial")
                            .build(),
                    ))
                    .build(),
            ))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("invalid controlled cycle commit");

    let tabs: Vec<_> = surface
        .store()
        .live_nodes()
        .filter(|&id| {
            surface
                .store()
                .try_row::<Accessibility>(id)
                .is_some_and(|a| a.role() == Some(AriaRole::Tab))
        })
        .collect();
    assert_eq!(tabs.len(), 2);
    let selected_count = tabs
        .iter()
        .filter(|&&id| {
            surface
                .store()
                .try_row::<Accessibility>(id)
                .and_then(|a| a.selected())
                == Some(AriaTriState::True)
        })
        .count();
    let focusable_count = tabs
        .iter()
        .filter(|&&id| {
            surface
                .store()
                .try_row::<Interaction>(id)
                .and_then(|i| i.tab_index())
                == Some(0)
        })
        .count();
    assert_eq!(selected_count, 1, "fallback tab 0 must stay aria-selected=true");
    assert_eq!(focusable_count, 1, "fallback tab 0 must keep tabIndex=0");
    // RTL chevron uses `‹` when collapsed.
    assert!(collect_all_texts(&surface).iter().any(|t| t == "‹"));

    // 2. NumberTickerSpring initialized with NaN/Inf recovers cleanly when retargeted.
    let mut nan_spring = NumberTickerSpring::new(f64::NAN, SpringSpec::snappy());
    assert_eq!(nan_spring.value(), 0.0);
    nan_spring.retarget(19.0);
    assert!(!nan_spring.is_settled());
    for _ in 0..120 {
        if nan_spring.step(1.0 / 120.0, false) {
            break;
        }
    }
    assert!((nan_spring.value() - 19.0).abs() < 0.05, "got {}", nan_spring.value());
}

#[test]
fn pricing_helpers_number_ticker_formatting_and_glide_track_are_zero_alloc() {
    use nativeview_ui::{GlidePhase, GlideTrackState};

    assert_eq!(format_ticker_value(-0.0, 0), "0");
    assert_eq!(format_ticker_value(-0.0001, 2), "0.00");
    assert_eq!(format_ticker_value(1e-10, 10), "0.0000000001");
    assert_eq!(format_ticker_value(19.0, 0), "19");
    assert_eq!(format_ticker_value(19.99, 2), "19.99");
    assert_eq!(format_ticker_value(f64::NAN, 0), "0");
    assert_eq!(format_ticker_value(f64::INFINITY, 0), "0");
    assert_eq!(format_see_all_features(1), "See 1 feature");
    assert_eq!(format_see_all_features(10), "See all 10 features");

    let cycles = pro_pricing_cycles();
    let features = pro_pricing_features();
    let mut track = GlideTrackState::new().with_initial(Some("monthly"));
    let _ = track.update(Some("yearly"), 16.0, false);

    let (_, stats) = measure_allocs(|| {
        let yearly = resolve_active_cycle(&cycles, "yearly").expect("yearly");
        assert_eq!(yearly.amount, 19.0);
        let fallback = resolve_active_cycle(&cycles, "missing").expect("fallback");
        assert_eq!(fallback.id, "monthly");
        let (vis, more) = partition_features(&features, 4);
        assert_eq!(vis.len(), 4);
        assert_eq!(more.len(), 6);
        let snap = track.update(Some("monthly"), 32.0, false);
        assert_eq!(snap.phase, GlidePhase::Gliding);
        black_box(snap.visible);
    });
    assert_eq!(
        stats.allocs, 0,
        "pricing lookup, feature partitioning, and glide track update must allocate 0 bytes"
    );
}

#[test]
fn animated_tabs_pill_uses_anchor_glide_and_supports_hover_glide() {
    use nativeview_abi::InteractionEvent;
    use nativeview_tables::tables::{DebugId, Responsive, Visual};
    use nativeview_ui::glide_anchor_name;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                AnimatedTabsPill::builder()
                    .default_value("monthly")
                    .hover_glide(true)
                    .triggers(vec![
                        PillTab::new("monthly", "Monthly"),
                        PillTab::new("yearly", "Yearly").badge("Save $60"),
                    ])
                    .build(),
            ))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).expect("commit 1");

    let active_ind = surface
        .store()
        .live_nodes()
        .find(|&id| {
            surface
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == "tabs-active-indicator")
        })
        .expect("active pill indicator from shared TabList");
    let hover_ind = surface
        .store()
        .live_nodes()
        .find(|&id| {
            surface
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == "tabs-hover-indicator")
        })
        .expect("hover pill indicator from shared TabList");

    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("monthly")
    );
    assert!(surface.store().row::<Visual>(hover_ind).opacity().abs() < 1e-3);

    let yearly_tab = find_tab_with_text(&surface, "Yearly");
    let mut batch = EventBatchBuf::new();
    batch.push_pointer(nativeview_abi::PointerEventInput {
        pointer_type: nativeview_abi::NV_POINTER_TYPE_MOUSE,
        flags: nativeview_abi::EventFlags::NO_BUBBLE,
        ..nativeview_abi::PointerEventInput::at(
            SurfaceId::ROOT,
            yearly_tab,
            TimestampUs(16_000),
            InteractionEvent::PointerEnter,
            100.0,
            10.0,
        )
    });
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).expect("commit 2");
    assert_eq!(
        surface.store().row::<Responsive>(hover_ind).anchor_target(),
        glide_anchor_name("yearly")
    );
    assert!((surface.store().row::<Visual>(hover_ind).opacity() - 1.0).abs() < 1e-3);

    press_node(&mut surface, yearly_tab, 32_000);
    surface.commit_to(FrameId(3), &mut headless).expect("commit 3");
    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("yearly")
    );
}

#[test]
fn marquee_measured_dual_track_wraps_dynamically_supports_rtl_hover_pause_and_reduced_motion() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{
        EventFlags, InteractionEvent, LayoutEventInput, PointerEventInput, NV_POINTER_TYPE_MOUSE,
    };
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::{Accessibility, DebugId, PointerEvents, Transform};
    use nativeview_tables::LayoutDirection;

    // 1. Controller unit checks: pre-measure reverse parking, dynamic measured width wrap,
    //    resize re-wrap, all 4 LTR/RTL × forward/reverse quadrants, and reduced_motion reset.
    {
        let rt = ReactiveRuntime::new();
        let _guard = rt.enter();
        let ctrl = MarqueeController::new(100.0);

        // Before layout measures a positive span, reverse mode stays parked at 0.0 (no stride snap).
        ctrl.advance(0.5, false);
        assert_eq!(ctrl.translate_x(false, true, false), 0.0);
        assert_eq!(ctrl.translate_x(true, true, false), 0.0);
        ctrl.reset();

        ctrl.set_measured_width(240.0);
        assert!((ctrl.measured_width_px() - 240.0).abs() < 1e-4);

        // Advance 2.5 s at 100 px/s -> 250 px wraps modulo measured 240 px to 10 px (NOT 600 px).
        ctrl.advance(2.5, false);
        assert!((ctrl.offset_px() - 10.0).abs() < 1e-3, "got {}", ctrl.offset_px());

        // LTR forward (-10), LTR reverse (10 - 240 = -230), RTL forward (+10), RTL reverse (240 - 10 = +230).
        assert!((ctrl.translate_x(false, false, false) - (-10.0)).abs() < 1e-3);
        assert!((ctrl.translate_x(false, true, false) - (-230.0)).abs() < 1e-3);
        assert!((ctrl.translate_x(true, false, false) - 10.0).abs() < 1e-3);
        assert!((ctrl.translate_x(true, true, false) - 230.0).abs() < 1e-3);
        assert_eq!(ctrl.translate_x(false, false, true), 0.0);
        assert_eq!(ctrl.translate_x(true, true, true), 0.0);

        // Dynamic shrink re-wraps current offset cleanly without jumping out of bounds.
        ctrl.advance(1.8, false); // offset = 190.0
        ctrl.set_measured_width(120.0);
        assert!((ctrl.offset_px() - 70.0).abs() < 1e-3, "expected 70.0 after shrink, got {}", ctrl.offset_px());

        // Paused advance is a no-op; reduced_motion advance resets offset_px to 0.0.
        ctrl.set_paused(true);
        ctrl.advance(0.5, false);
        assert!((ctrl.offset_px() - 70.0).abs() < 1e-3);
        ctrl.set_paused(false);
        ctrl.advance(0.5, true);
        assert_eq!(ctrl.offset_px(), 0.0);
    }

    // 2. Live surface: real layout measurement via `use_node_rect`, dual-track `aria-hidden` +
    //    `inert` + `pointer-events: none` clone, RTL direction positive translate_x, hover
    //    pause/resume, and reactive `reduced_motion` toggle unmounting clone & resetting offset.
    let dt_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));
    let rm_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let dt_cap = Rc::clone(&dt_slot);
    let rm_cap = Rc::clone(&rm_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let local_dt = LocalSignal::new(0.0f32);
        let local_rm = LocalSignal::new(false);
        dt_cap.set(Some(local_dt));
        rm_cap.set(Some(local_rm));
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                ScopedTheme::with_env(move || {
                    let mut env = nativeview_style::StyleEnv::default();
                    env.reduced_motion = local_rm.get();
                    env
                })
                .children(AnyView::new(
                    Marquee::builder()
                        .speed_px_per_sec(100.0)
                        .gap_px(20.0)
                        .direction(Some(LayoutDirection::Rtl))
                        .tick_dt_s(Some(local_dt))
                        .children(ChildrenFn::new(|| {
                            AnyView::new(
                                Node::new()
                                    .style(TypedStyle::new().width_px(180.0).height_px(24.0))
                                    .child(Text("Logo")),
                            )
                        }))
                        .build(),
                )),
            ))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).expect("commit 1");

    let find_slot = |s: &ReactiveSurface, slot: &str| {
        s.store().live_nodes().find(|&id| {
            s.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == slot)
        })
    };

    let root = find_slot(&surface, "marquee").expect("marquee root");
    let strip = find_slot(&surface, "marquee-strip").expect("marquee strip");
    let primary = find_slot(&surface, "marquee-track").expect("primary track");
    let clone = find_slot(&surface, "marquee-track-clone").expect("clone track mounted");

    // Feed real Taffy-computed track rect (180 px item + 20 px trailing seam gap = 200 px)
    // through `LayoutEventInput` so `use_node_rect` populates `measured_width_px`.
    let rect = headless.layout_of(primary).expect("primary track laid out");
    assert!(
        (rect.width - 200.0).abs() < 1.0,
        "expected 180px item + 20px trailing gap = 200px, got {}",
        rect.width
    );
    let mut init_batch = EventBatchBuf::with_capacity(8, 0);
    init_batch.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: primary,
        timestamp: TimestampUs::ZERO,
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    });
    surface.dispatch_events(init_batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).expect("commit 2");
    assert!(
        surface
            .store()
            .try_row::<Accessibility>(clone)
            .is_some_and(|a| a.hidden()),
        "clone track must be aria-hidden so assistive tech reads items once"
    );
    let clone_interaction = surface
        .store()
        .try_row::<Interaction>(clone)
        .expect("clone interaction row");
    assert!(
        clone_interaction.inert(),
        "clone track must be inert so focus_query skips cloned focusable children"
    );
    assert_eq!(
        clone_interaction.pointer_events(),
        Some(PointerEvents::None),
        "clone track must disable pointer events so cloned children cannot be clicked"
    );

    // Tick 2.15 s at 100 px/s -> 215 px wraps modulo measured 200 px to +15 px in RTL.
    let dt = dt_slot.get().expect("dt signal");
    let rm = rm_slot.get().expect("rm signal");
    surface.runtime().run(|| dt.set(2.15));
    surface.commit_to(FrameId(3), &mut headless).expect("commit 3");
    let tx_rtl = surface
        .store()
        .try_row::<Transform>(strip)
        .expect("strip transform")
        .translate_x();
    assert!(
        (tx_rtl - 15.0).abs() < 1.0,
        "RTL measured 200px track after 215px advance must wrap to +15px, got {tx_rtl}"
    );

    // PointerEnter pauses advance; PointerLeave resumes it.
    let mut enter_batch = EventBatchBuf::new();
    enter_batch.push_pointer(PointerEventInput {
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::NO_BUBBLE,
        ..PointerEventInput::at(
            SurfaceId::ROOT,
            root,
            TimestampUs(16_000),
            InteractionEvent::PointerEnter,
            10.0,
            10.0,
        )
    });
    surface.dispatch_events(enter_batch.as_validated());
    surface.runtime().run(|| dt.set(0.5));
    surface.commit_to(FrameId(4), &mut headless).expect("commit 4");
    let tx_paused = surface
        .store()
        .try_row::<Transform>(strip)
        .expect("strip transform")
        .translate_x();
    assert!((tx_paused - tx_rtl).abs() < 1e-3, "hover pause must freeze marquee");

    let mut leave_batch = EventBatchBuf::new();
    leave_batch.push_pointer(PointerEventInput {
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::NO_BUBBLE,
        ..PointerEventInput::at(
            SurfaceId::ROOT,
            root,
            TimestampUs(32_000),
            InteractionEvent::PointerLeave,
            10.0,
            10.0,
        )
    });
    surface.dispatch_events(leave_batch.as_validated());
    surface.runtime().run(|| dt.set(0.25));
    surface.commit_to(FrameId(5), &mut headless).expect("commit 5");
    let tx_resumed = surface
        .store()
        .try_row::<Transform>(strip)
        .expect("strip transform")
        .translate_x();
    assert!(
        (tx_resumed - (tx_rtl + 25.0)).abs() < 1.0,
        "pointer leave must resume marquee by +25px, got {tx_resumed}"
    );

    // Enabling `reduced_motion` unmounts the clone track and resets offset/translation to 0.0.
    surface.runtime().run(|| rm.set(true));
    surface.commit_to(FrameId(6), &mut headless).expect("commit 6");
    assert!(
        find_slot(&surface, "marquee-track-clone").is_none(),
        "reduced_motion must unmount the clone track on the live surface"
    );
    let tx_reduced = surface
        .store()
        .try_row::<Transform>(strip)
        .map_or(0.0, |t| t.translate_x());
    assert!(
        tx_reduced.abs() < 1e-3,
        "reduced_motion must reset strip translate_x to 0.0, got {tx_reduced}"
    );

    // Disabling `reduced_motion` remounts the clone track and resumes cleanly from 0.0.
    surface.runtime().run(|| rm.set(false));
    surface.commit_to(FrameId(7), &mut headless).expect("commit 7");
    assert!(
        find_slot(&surface, "marquee-track-clone").is_some(),
        "disabling reduced_motion must remount the clone track"
    );
    surface.runtime().run(|| dt.set(0.1));
    surface.commit_to(FrameId(8), &mut headless).expect("commit 8");
    let tx_after_rm = surface
        .store()
        .try_row::<Transform>(strip)
        .expect("strip transform")
        .translate_x();
    assert!(
        (tx_after_rm - 10.0).abs() < 1.0,
        "after reduced_motion reset, a 0.1s tick at 100px/s must resume from 0.0 to +10px, got {tx_after_rm}"
    );
}
