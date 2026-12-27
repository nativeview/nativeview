//! Accessible, responsive [`VersionTimeline`] scrubber and comparison selector view.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify};
use nativeview_reactive::{create_effect, untrack, Callback, CopyProp, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaOrientation, AriaRole, FlexWrap, Overflow, ScrollAxes};
use nativeview_tables::LayoutDirection;
use nativeview_tables::StylePatchExt;
use nativeview_view::{
    component, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, ScrollProps, Show,
    Text, View,
};

use crate::components::interactive::InteractionProps;
use crate::components::version_timeline::handle::{use_version_timeline, VersionTimelineHandle};
use crate::components::version_timeline::state::{
    RevisionStop, VersionTimelineAction, VersionTimelineMode,
};
use crate::components::version_timeline::stop::render_stop_node;
use crate::parts::{
    compact_toggle_chip, compact_toolbar_button, html_data_attrs_mod, use_is_rtl,
};
use crate::theme::use_theme;

/// Accessible dated revision scrubber and two-point comparison selector.
///
/// Renders a compact, horizontally scrollable revision rail (`role="tablist"` with roving
/// keyboard navigation in single mode, dual-selection indicators with range tinting in compare
/// mode), prev/next stepping controls, and optional zero-JS SSR links (`RevisionStop::href`) when
/// the `linking` feature is enabled.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn VersionTimeline(
    /// Optional external [`VersionTimelineHandle`] from [`use_version_timeline`].
    #[prop(optional, strip_option)]
    handle: Option<VersionTimelineHandle>,
    /// Ordered revision stops used when `handle` is omitted (reactively synced when reactive).
    #[prop(default)]
    stops: OptProp<Vec<RevisionStop>>,
    /// When `true` (default) and at least two stops exist, shows the Compare mode toggle.
    #[prop(default = true)]
    allow_compare: Prop<bool>,
    /// Accessible label for the revision rail (defaults to `"Revision timeline"`).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Optional explicit text/layout direction overriding ambient locale RTL.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Invoked whenever the active target revision index changes.
    #[prop(optional, strip_option, into)]
    on_select: Option<Callback<usize>>,
    /// Invoked whenever the active comparison pair `(earlier, later)` changes (`None` when leaving
    /// compare mode).
    #[prop(optional, strip_option, into)]
    on_compare_change: Option<Callback<Option<(usize, usize)>>>,
    /// Invoked whenever the timeline switches between `Single` and `Compare` modes.
    #[prop(optional, strip_option, into)]
    on_mode_change: Option<Callback<VersionTimelineMode>>,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let stops_copy = stops.into_copy();
    let allow_compare_copy = allow_compare.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let direction_copy = direction.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let owns_handle = handle.is_none();
    let tl = handle.unwrap_or_else(|| {
        untrack(|| use_version_timeline(stops_copy.get().unwrap_or_default()))
    });

    if owns_handle && stops_copy.is_reactive() {
        create_effect(move || {
            if let Some(next) = stops_copy.get() {
                tl.set_stops(next);
            }
        });
    }

    let notify_after = move |prev_sel: Option<usize>,
                             prev_pair: Option<(usize, usize)>,
                             prev_mode: VersionTimelineMode| {
        let cur_sel = untrack(|| tl.selected_index());
        let cur_pair = untrack(|| tl.ordered_compare_pair());
        let cur_mode = untrack(|| tl.mode());
        if cur_sel != prev_sel
            && let Some(idx) = cur_sel
            && let Some(cb) = on_select
        {
            let _ = cb.try_call(idx);
        }
        if cur_mode != prev_mode
            && let Some(cb) = on_mode_change
        {
            let _ = cb.try_call(cur_mode);
        }
        if cur_pair != prev_pair
            && let Some(cb) = on_compare_change
        {
            let _ = cb.try_call(cur_pair);
        }
    };

    let dispatch = move |action: VersionTimelineAction| {
        let prev_sel = untrack(|| tl.selected_index());
        let prev_pair = untrack(|| tl.ordered_compare_pair());
        let prev_mode = untrack(|| tl.mode());
        if tl.apply(action) {
            notify_after(prev_sel, prev_pair, prev_mode);
        }
    };

    let header_bar = render_header_bar(tl, allow_compare_copy, direction_copy, dispatch);

    let empty_view = Show::new(
        move || tl.with_stops(|s| s.is_empty()),
        move || {
            Node::new()
                .test_id("version-timeline-empty")
                .data_slot("version-timeline-empty")
                .aria(AriaProps::new().role(AriaRole::Status))
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .padding(t.spacing.md)
                        .color(t.text.tertiary)
                        .font_size(t.typography.ui.size)
                })
                .child(Text("No revisions available"))
        },
    );

    let rail = Show::new(
        move || tl.with_stops(|s| !s.is_empty()),
        move || {
            let items = For::new(
                move || {
                    tl.stops()
                        .into_iter()
                        .enumerate()
                        .collect::<Vec<(usize, RevisionStop)>>()
                },
                |(idx, stop): &(usize, RevisionStop)| (*idx, stop.id.clone()),
                move |entry_sig: ReadSignal<(usize, RevisionStop)>| {
                    render_stop_node(tl, entry_sig, direction_copy, dispatch, notify_after)
                },
            );

            Node::new()
                .test_id("version-timeline-rail")
                .data_slot("version-timeline-rail")
                .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
                .with(InteractionProps::new().roving_focus_group(true))
                .aria(
                    AriaProps::new()
                        .role(AriaRole::TabList)
                        .label(OptTextProp::Derived(Box::new(move || {
                            Some(
                                aria_label_copy
                                    .get()
                                    .unwrap_or(Cow::Borrowed("Revision timeline")),
                            )
                        })))
                        .orientation(AriaOrientation::Horizontal)
                        .multiselectable(move || tl.mode() == VersionTimelineMode::Compare),
                )
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Stretch)
                        .gap(t.spacing.sm)
                        .padding_xy(t.spacing.md, t.spacing.sm)
                        .width_pct(100.0)
                        .min_width_px(0.0)
                })
                .child(items)
        },
    );

    let summary_footer = Show::new(
        move || {
            tl.with_state(|s| {
                s.selected_stop()
                    .and_then(|st| st.summary.as_deref())
                    .is_some_and(|text| !text.is_empty())
            })
        },
        move || {
            Node::new()
                .test_id("version-timeline-summary")
                .data_slot("version-timeline-summary")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .padding_xy(t.spacing.md, t.spacing.xs)
                        .border_top_width(1.0)
                        .border_top_color(t.border.subtle)
                        .color(t.text.secondary)
                        .font_size(t.typography.caption.size)
                })
                .child(Text(move || {
                    tl.with_state(|s| {
                        s.selected_stop()
                            .and_then(|st| st.summary.clone())
                            .unwrap_or_default()
                    })
                }))
        },
    );

    let mode_data = html_data_attrs_mod(move || {
        let mode_str = match tl.mode() {
            VersionTimelineMode::Single => "single",
            VersionTimelineMode::Compare => "compare",
        };
        vec![("mode".to_owned(), mode_str.to_owned())]
    });

    Node::new()
        .test_id(test_id)
        .data_slot("version-timeline")
        .with(mode_data)
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Region).label(
            OptTextProp::Derived(Box::new(move || {
                Some(
                    aria_label_copy
                        .get()
                        .unwrap_or(Cow::Borrowed("Revision timeline")),
                )
            })),
        ))
        .style(move || {
            let t = use_theme();
            let mut s = TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .bg(t.surface.base)
                .border(1.0, t.border.default)
                .radius(t.radius.lg)
                .overflow(Overflow::Hidden);
            if let Some(dir) = direction_copy.get() {
                s = s.direction(dir);
            }
            s.merge_opt(nv_style_copy.get().as_ref())
        })
        .child(header_bar)
        .child(empty_view)
        .child(rail)
        .child(summary_footer)
}

fn render_header_bar(
    tl: VersionTimelineHandle,
    allow_compare: CopyProp<bool>,
    direction: CopyProp<Option<LayoutDirection>>,
    dispatch: impl Fn(VersionTimelineAction) + Copy + 'static,
) -> impl View {
    let status_caption = Text(move || {
        tl.with_state(|s| match s.mode() {
            VersionTimelineMode::Compare => {
                if let Some((base_i, target_i)) = s.raw_compare_pair()
                    && let (Some(base), Some(target)) =
                        (s.stops().get(base_i), s.stops().get(target_i))
                {
                    format!("Comparing {} → {}", base.label, target.label)
                } else {
                    "Compare mode".to_owned()
                }
            }
            VersionTimelineMode::Single => match s.selected_stop() {
                Some(stop) if !stop.date_iso.is_empty() => {
                    format!("{} · {}", stop.label, stop.date_iso)
                }
                Some(stop) => stop.label.clone(),
                None => "Revisions".to_owned(),
            },
        })
    })
    .test_id("version-timeline-heading")
    .data_slot("version-timeline-heading")
    .style(move || {
        let t = use_theme();
        TypedStyle::new()
            .color(t.text.primary)
            .font_size(t.typography.label.size)
            .font_weight(600)
    });

    let prev_btn = compact_toolbar_button(
        "version-timeline-prev",
        move || if use_is_rtl(direction.get()) { "›" } else { "‹" },
        "Previous revision",
        move || tl.with_state(|s| s.can_step_prev()),
        move || dispatch(VersionTimelineAction::Prev),
    );
    let next_btn = compact_toolbar_button(
        "version-timeline-next",
        move || if use_is_rtl(direction.get()) { "‹" } else { "›" },
        "Next revision",
        move || tl.with_state(|s| s.can_step_next()),
        move || dispatch(VersionTimelineAction::Next),
    );

    let swap_btn = Show::new(
        move || tl.mode() == VersionTimelineMode::Compare,
        move || {
            compact_toolbar_button(
                "version-timeline-swap",
                "Swap",
                "Swap compared revisions",
                true,
                move || dispatch(VersionTimelineAction::SwapCompare),
            )
        },
    );

    let compare_btn = Show::new(
        move || allow_compare.get() && tl.with_state(|s| s.can_compare()),
        move || {
            compact_toggle_chip(
                Some("version-timeline-compare".to_owned()),
                "Compare",
                move || tl.mode() == VersionTimelineMode::Compare,
                move || dispatch(VersionTimelineAction::ToggleCompare),
            )
        },
    );

    Node::new()
        .test_id("version-timeline-header")
        .data_slot("version-timeline-header")
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(t.spacing.sm)
                .padding_xy(t.spacing.md, t.spacing.xs)
                .bg(t.surface.subtle)
                .border_bottom_width(1.0)
                .border_bottom_color(t.border.subtle)
                .at_with(MediaQuery::compact(), |p| {
                    p.padding_xy(t.spacing.sm, t.spacing.xs)
                })
        })
        .child(status_caption)
        .child(
            Node::new()
                .data_slot("version-timeline-controls")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                })
                .child(prev_btn)
                .child(next_btn)
                .child(swap_btn)
                .child(compare_btn),
        )
}
