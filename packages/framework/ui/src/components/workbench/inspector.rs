//! Accessible [`TimeTravelInspector`] component for live `StateSlab` snapshot recording,
//! keyboard-navigable timeline scrubbing, and binary slot-level diff inspection.

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::{untrack, Memo, SlotChangeKind};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_view::{
    component, AriaProps, ForKeyed, ModifierList, Node, OptProp, OptTextProp, Text, TextProp, View,
};

use crate::components::workbench::handle::TimeTravelHandle;
use crate::components::workbench::timeline::TimeTravelFrame;
use crate::parts::compact_toolbar_button;
use crate::components::interactive::{with_subtle_nav_states, InteractionProps};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

static NEXT_INSPECTOR_ID: AtomicU64 = AtomicU64::new(1);

#[inline]
fn change_prefix(kind: SlotChangeKind) -> &'static str {
    match kind {
        SlotChangeKind::Added => "+",
        SlotChangeKind::Removed => "-",
        SlotChangeKind::Modified => "~",
        SlotChangeKind::TypeChanged => "!",
    }
}

/// Accessible interactive time-travel state-replay inspector panel displaying live `StateSlab`
/// snapshot checkpoints, keyboard-navigable scrubbing (`ArrowUp`/`ArrowDown`/`Home`/`End`),
/// transport controls (`Record`/`Back`/`Forward`/`Latest`), and binary slot-level diffs.
#[component]
pub fn TimeTravelInspector(
    timeline: TimeTravelHandle,
    #[prop(default = "Time-Travel State Inspector")] title: TextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
) -> impl View {
    let title = title.into_copy();
    let nv_style = nv_style.into_copy();
    let test_id = test_id.into_copy();
    let base_id = untrack(|| {
        test_id.get().map_or_else(
            || {
                let n = NEXT_INSPECTOR_ID.fetch_add(1, Ordering::Relaxed);
                format!("nv-time-travel-{n}")
            },
            |t| t.as_ref().to_owned(),
        )
    });

    let btn_id = |suffix: &str| format!("{base_id}-{suffix}");
    let list_base = base_id.clone();
    let active_desc_base = base_id.clone();

    // Build one sorted `(frame_id, formatted_row_label)` index per timeline mutation so row
    // rendering runs O(log N) per row instead of O(N²) linear scans.
    let row_index: Memo<Rc<Vec<(u64, String)>>> = Memo::new(move || {
        let entries = timeline
            .try_with_timeline(|tl| {
                tl.iter()
                    .enumerate()
                    .map(|(idx, f): (usize, &TimeTravelFrame)| {
                        (f.id, format!("#{idx} {} ({} Δ)", f.label, f.diff_from_prev.len()))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Rc::new(entries)
    });

    let header = Node::new()
        .aria(AriaProps::new().role(AriaRole::Group).label("Time-travel replay controls"))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .gap(theme.spacing.xs)
                .padding_bottom(theme.spacing.xs)
        })
        .child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .color(theme.text.primary)
                        .font_size(theme.typography.label.size)
                        .font_weight(theme.typography.label.weight)
                })
                .child(Text(move || {
                    let total = timeline.len();
                    let cur = timeline.cursor().map_or(0, |c| c + 1);
                    let slots = timeline
                        .try_with_timeline(|tl| tl.current().map_or(0, |f| f.summary.slot_count))
                        .unwrap_or(0);
                    format!("{} ({cur}/{total} • {slots} slots)", title.get())
                })),
        )
        .child(compact_toolbar_button(
            Some(btn_id("record")),
            "Record",
            "Record state snapshot",
            || true,
            move || {
                let next_id = timeline.next_frame_id();
                let _ = timeline.record_checkpoint(format!("Checkpoint #{next_id}"));
            },
        ))
        .child(compact_toolbar_button(
            Some(btn_id("back")),
            "Back",
            "Step backward one snapshot",
            move || timeline.can_step_back(),
            move || {
                let _ = timeline.step_back();
            },
        ))
        .child(compact_toolbar_button(
            Some(btn_id("forward")),
            "Forward",
            "Step forward one snapshot",
            move || timeline.can_step_forward(),
            move || {
                let _ = timeline.step_forward();
            },
        ))
        .child(compact_toolbar_button(
            Some(btn_id("latest")),
            "Latest",
            "Jump to latest snapshot",
            move || timeline.can_step_forward(),
            move || {
                let _ = timeline.jump_to_latest();
            },
        ));

    let frame_list = Node::new()
        .test_id(format!("{base_id}-list"))
        .aria(
            AriaProps::new()
                .role(AriaRole::ListBox)
                .label("Recorded state snapshots")
                .active_descendant(OptTextProp::Derived(Box::new(move || {
                    timeline
                        .try_with_timeline(|tl| {
                            tl.current()
                                .map(|f| Cow::Owned(format!("{active_desc_base}-frame-{}", f.id)))
                        })
                        .flatten()
                }))),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .on_key(InteractionEvent::KeyDown, move |ev_cx| {
            let ev = ev_cx.event();
            if ev.alt() || ev.ctrl() || ev.meta() || ev.is_composing() {
                return;
            }
            match ev.key() {
                "ArrowUp" | "ArrowLeft" => {
                    ev_cx.prevent_default();
                    if timeline.can_step_back() {
                        let _ = timeline.step_back();
                    }
                }
                "ArrowDown" | "ArrowRight" => {
                    ev_cx.prevent_default();
                    if timeline.can_step_forward() {
                        let _ = timeline.step_forward();
                    }
                }
                "Home" => {
                    ev_cx.prevent_default();
                    if !timeline.is_empty() {
                        let _ = timeline.jump_to(0);
                    }
                }
                "End" => {
                    ev_cx.prevent_default();
                    if !timeline.is_empty() {
                        let _ = timeline.jump_to_latest();
                    }
                }
                _ => {}
            }
        })
        .style(move || {
            let theme = use_theme();
            TypedStyle::new().flex_col().gap(theme.spacing.xs)
        })
        .child(ForKeyed::new(
            move || {
                row_index
                    .get()
                    .iter()
                    .map(|(id, _)| *id)
                    .collect::<Vec<u64>>()
            },
            move |id: u64| {
                let row_id = format!("{list_base}-frame-{id}");
                let is_selected = move || {
                    timeline
                        .try_with_timeline(|tl| tl.current().is_some_and(|f| f.id == id))
                        .unwrap_or(false)
                };
                Node::new()
                    .debug_id(row_id.clone())
                    .test_id(row_id)
                    .aria(AriaProps::new().role(AriaRole::Option).selected(move || {
                        Some(if is_selected() {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    }))
                    .on_press(move |_| {
                        let found_idx = untrack(|| {
                            row_index
                                .get()
                                .binary_search_by_key(&id, |(fid, _)| *fid)
                                .ok()
                        });
                        if let Some(idx) = found_idx {
                            let _ = timeline.jump_to(idx);
                        }
                    })
                    .style(move || {
                        let theme = use_theme();
                        let active = is_selected();
                        let bg = if active {
                            theme.status.accent.subtle
                        } else {
                            ColorRgba::TRANSPARENT
                        };
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .flex_row()
                                .padding_xy(theme.spacing.sm, theme.spacing.xs)
                                .surface(TypedSurfaceStyle {
                                    background: bg,
                                    border_width: 0.0,
                                    border_color: ColorRgba::TRANSPARENT,
                                    border_radius: theme.radius.sm,
                                    opacity: 1.0,
                                    box_shadow: None,
                                })
                                .color(if active {
                                    theme.text.primary
                                } else {
                                    theme.text.secondary
                                })
                                .font_size(theme.typography.caption.size)
                                .font_weight(theme.typography.caption.weight),
                            &theme,
                            active,
                        )
                    })
                    .child(Text(move || {
                        let rows = row_index.get();
                        rows.binary_search_by_key(&id, |(fid, _)| *fid)
                            .ok()
                            .map_or_else(String::new, |idx| rows[idx].1.clone())
                    }))
            },
        ));

    let diff_panel = Node::new()
        .test_id(format!("{base_id}-diff"))
        .aria(
            AriaProps::new()
                .role(AriaRole::Status)
                .label("Selected snapshot diff"),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .padding(theme.spacing.sm)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.subtle,
                    border_width: 1.0,
                    border_color: theme.border.subtle,
                    border_radius: theme.radius.sm,
                    opacity: 1.0,
                    box_shadow: None,
                })
                .color(theme.text.secondary)
                .font_size(theme.typography.caption.size)
                .font_weight(theme.typography.caption.weight)
        })
        .child(Text(move || {
            timeline
                .try_with_timeline(|tl| match tl.current() {
                    None => "No snapshots recorded".to_owned(),
                    Some(frame) if frame.diff_from_prev.is_empty() => {
                        format!("Baseline snapshot ({} live slots)", frame.summary.slot_count)
                    }
                    Some(frame) => {
                        let mut out = String::new();
                        for (i, ch) in frame.diff_from_prev.iter().enumerate() {
                            if i > 0 {
                                out.push_str(", ");
                            }
                            out.push_str(change_prefix(ch.kind));
                            out.push_str(&format!("0x{:016x}", ch.key));
                        }
                        out
                    }
                })
                .unwrap_or_else(|| "No snapshots recorded".to_owned())
        }));

    Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.sm)
                .padding(theme.spacing.md)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.raised,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.lg,
                    opacity: 1.0,
                    box_shadow: None,
                })
                .merge_opt(nv_style.get().as_ref())
        })
        .child(header)
        .child(frame_list)
        .child(diff_panel)
}
