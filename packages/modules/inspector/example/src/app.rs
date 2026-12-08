//! Interactive `view!` showcase UI driving `nativeview-inspector` (`InspectorFlags`,
//! `InspectorNodeSnapshot`, `CompactEdges`, `LayoutWarningFlags`, `InspectorHeatTracker`) across
//! Skia desktop (`nativeview-inspector-skia`) and Web/WASM (`nativeview-inspector-web`).

use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_inspector::InspectorFlags;
use nativeview_reactive::{LocalSignal, use_shared_signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, View, component, view};

pub use crate::panels::STAGE_BG;
use crate::panels::{PANEL_BG, SUBTLE_WELL, sample_stage, telemetry_panel};
use crate::state::{
    DEFAULT_INSPECTOR_FLAGS, FlagToggle, InspectorUiBridge, SampleTarget, ShowcaseHeatModel,
};

/// Optional callback notified whenever the user updates active flags or selected node target.
pub type UiSyncCallback = Rc<dyn Fn(InspectorFlags, SampleTarget)>;

/// Root interactive `view!` component for the standalone `nativeview-inspector` showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    showcase_view(InspectorUiBridge::new(), None)
}

/// Constructs the showcase UI bound to an explicit [`InspectorUiBridge`] and optional host notifier.
pub fn showcase_view(bridge: InspectorUiBridge, on_sync: Option<UiSyncCallback>) -> impl View {
    let flags = use_shared_signal(&bridge.flags_signal());
    let target = use_shared_signal(&bridge.target_signal());
    let live_snapshot = use_shared_signal(&bridge.live_snapshot_signal());
    let heat = LocalSignal::new(ShowcaseHeatModel::new());

    let notify = move |next_flags: InspectorFlags, next_target: SampleTarget| {
        if let Some(cb) = on_sync.as_ref() {
            cb(next_flags, next_target);
        }
    };

    let apply_flags = {
        let (b, f, s, n) = (bridge.clone(), flags.clone(), live_snapshot.clone(), notify.clone());
        move |next: InspectorFlags| {
            f.set(next);
            if !next.is_enabled() {
                s.set(None);
            }
            b.bump_version();
            n(next, b.target());
        }
    };
    let toggle_flag = {
        let (b, apply) = (bridge.clone(), apply_flags.clone());
        move |bit: InspectorFlags| apply(b.flags().toggle(bit))
    };
    let select_target = {
        let (b, t, n) = (bridge.clone(), target.clone(), notify.clone());
        move |next: SampleTarget| {
            t.set(next);
            b.bump_version();
            n(b.flags(), next);
        }
    };
    let reset_all = {
        let (b, f, t, s, n) = (
            bridge.clone(),
            flags.clone(),
            target.clone(),
            live_snapshot.clone(),
            notify.clone(),
        );
        move || {
            let mut h = heat.peek();
            h.reset();
            heat.set(h);
            f.set(DEFAULT_INSPECTOR_FLAGS);
            t.set(SampleTarget::BoxCard);
            s.set(None);
            b.bump_version();
            n(DEFAULT_INSPECTOR_FLAGS, SampleTarget::BoxCard);
        }
    };
    let trigger_churn = {
        let (b, n) = (bridge, notify);
        move || {
            let mut h = heat.peek();
            h.record_churn();
            heat.set(h);
            n(b.flags(), b.target());
        }
    };

    let flag_buttons: Vec<AnyView> = FlagToggle::ALL
        .into_iter()
        .map(|item| {
            let toggle = toggle_flag.clone();
            let flags_btn = flags.clone();
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if flags_btn.get().contains(item.flag()) {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| toggle(item.flag()),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let target_buttons: Vec<AnyView> = SampleTarget::ALL
        .into_iter()
        .map(|item| {
            let select = select_target.clone();
            let target_btn = target.clone();
            AnyView::new(view! {
                Button(
                    test_id: item.button_test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if target_btn.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| select(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let stage = sample_stage(target.clone(), heat);
    let telemetry = telemetry_panel(flags, target, live_snapshot, heat);
    let set_all_on = apply_flags.clone();
    let set_all_off = apply_flags;
    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "inspector-showcase-root",
                style: TypedStyle::col()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .bg(STAGE_BG)
                    .padding_top(38.0)
                    .padding_right(18.0)
                    .padding_bottom(16.0)
                    .padding_left(18.0)
                    .gap(12.0),
            ) {
                // Header (top 38px gutter leaves top-right clear for SkiaInspector HUD pill)
                Node(
                    style: TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(12.0),
                ) {
                    Node(style: TypedStyle::col().gap(2.0)) {
                        Text(
                            "Visual Layout Inspector Showcase",
                            test_id: "showcase-title",
                            style: move || TypedStyle::new().font_size(19.0).font_weight(700).color(use_theme().text.primary),
                        )
                        Text(
                            "nativeview-inspector · Box-model bands, stacking contexts, overflow warnings, and commit heat flashes",
                            style: move || TypedStyle::new().font_size(11.5).color(use_theme().text.secondary),
                        )
                    }
                    Badge(variant: BadgeVariant::Accent, label: "F12 / Cmd+Shift+I")
                }

                // Interactive toolbar: InspectorFlags toggles + target selector + churn/reset actions
                Node(
                    test_id: "inspector-toolbar",
                    style: TypedStyle::col()
                        .gap(8.0)
                        .padding_xy(12.0, 10.0)
                        .radius(10.0)
                        .bg(PANEL_BG)
                        .border(1.0, SUBTLE_WELL),
                ) {
                    Node(
                        style: TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Text("Flags", style: move || TypedStyle::new().width_px(48.0).font_size(11.5).font_weight(700).color(use_theme().text.secondary))
                        Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) { {flag_buttons} }
                        Button(
                            test_id: "flag-btn-all",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| set_all_on(DEFAULT_INSPECTOR_FLAGS),
                        ) { Text("All") }
                        Button(
                            test_id: "flag-btn-off",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| set_all_off(InspectorFlags::NONE),
                        ) { Text("Off") }
                    }

                    Node(
                        style: TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            Text("Target", style: move || TypedStyle::new().width_px(48.0).font_size(11.5).font_weight(700).color(use_theme().text.secondary))
                            Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) { {target_buttons} }
                        }
                        Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(6.0)) {
                            Button(
                                test_id: "action-churn",
                                size: ButtonSize::Sm,
                                variant: ButtonVariant::Primary,
                                on_press: move |()| trigger_churn(),
                            ) { Text("Trigger Churn") }
                            Button(
                                test_id: "action-reset",
                                size: ButtonSize::Sm,
                                variant: ButtonVariant::Outline,
                                on_press: move |()| reset_all(),
                            ) { Text("Reset") }
                        }
                    }
                }

                // Main 2-column workspace: left Sample Layout Stage + right Telemetry Panel
                Node(
                    style: TypedStyle::row()
                        .flex_grow(1.0)
                        .gap(14.0)
                        .align_items(FlexAlign::Stretch),
                ) {
                    {stage}
                    {telemetry}
                }
            }
        }
    }
}
