//! Reactive [`TimeTravelHandle`] (`use_time_travel`) and accessible [`TimeTravelInspector`]
//! component for live `StateSlab` snapshot recording, timeline scrubbing, and deterministic binary
//! slot-diff inspection.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_codec::CodecError;
use nativeview_reactive::{
    untrack, HydrationReport, LocalSignal, ReactiveRuntime, SlotChangeKind, SnapshotDiff,
    SnapshotError, StoredValue,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{
    component, AnyView, AriaProps, ForKeyed, ModifierList, Node, OptProp, OptTextProp, Text,
    TextProp, View,
};

use super::timeline::{TimeTravelFrame, TimeTravelTimeline, DEFAULT_MAX_TIMELINE_FRAMES};
use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// `Copy` reactive handle wrapping a [`TimeTravelTimeline`] bound to the active [`ReactiveRuntime`].
#[derive(Clone, Copy)]
pub struct TimeTravelHandle {
    timeline: StoredValue<TimeTravelTimeline>,
    runtime: StoredValue<Option<ReactiveRuntime>>,
    rev: LocalSignal<u64>,
    auto_clock: StoredValue<u64>,
}

impl PartialEq for TimeTravelHandle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.rev == other.rev
    }
}

impl Eq for TimeTravelHandle {}

/// Creates a [`TimeTravelHandle`] bound to the currently entered [`ReactiveRuntime`] (if any),
/// retaining up to `max_frames` snapshots.
#[inline]
pub fn use_time_travel(max_frames: usize) -> TimeTravelHandle {
    TimeTravelHandle {
        timeline: StoredValue::new(TimeTravelTimeline::new(max_frames)),
        runtime: StoredValue::new(ReactiveRuntime::current()),
        rev: LocalSignal::new(0),
        auto_clock: StoredValue::new(0),
    }
}

/// Creates a [`TimeTravelHandle`] with the default [`DEFAULT_MAX_TIMELINE_FRAMES`] capacity.
#[inline]
pub fn use_default_time_travel() -> TimeTravelHandle {
    use_time_travel(DEFAULT_MAX_TIMELINE_FRAMES)
}

impl TimeTravelHandle {
    #[inline]
    fn bump(&self) {
        let next = self.rev.with_untracked(|v| v.wrapping_add(1));
        let _ = self.rev.try_set(next);
    }

    fn with_runtime<R>(&self, f: impl FnOnce(&ReactiveRuntime) -> R) -> Option<R> {
        let mut f = Some(f);
        if let Some(res) = self
            .runtime
            .with(|opt| opt.as_ref().and_then(|rt| f.take().map(|cb| cb(rt))))
        {
            return Some(res);
        }
        let rt = ReactiveRuntime::current()?;
        f.take().map(|cb| cb(&rt))
    }

    /// Subscribes to timeline mutations and runs `f` with an immutable borrow of the timeline.
    #[inline]
    pub fn with_timeline<R>(&self, f: impl FnOnce(&TimeTravelTimeline) -> R) -> R {
        let _ = self.rev.get();
        self.timeline.with(f)
    }

    /// Number of recorded frames (reactive).
    #[inline]
    pub fn len(&self) -> usize {
        self.with_timeline(TimeTravelTimeline::len)
    }

    /// Returns `true` when no frames are recorded (reactive).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.with_timeline(TimeTravelTimeline::is_empty)
    }

    /// Active replay cursor index (reactive).
    #[inline]
    pub fn cursor(&self) -> Option<usize> {
        self.with_timeline(TimeTravelTimeline::cursor)
    }

    /// Whether stepping backward is currently enabled (reactive).
    #[inline]
    pub fn can_step_back(&self) -> bool {
        self.with_timeline(TimeTravelTimeline::can_step_back)
    }

    /// Whether stepping forward is currently enabled (reactive).
    #[inline]
    pub fn can_step_forward(&self) -> bool {
        self.with_timeline(TimeTravelTimeline::can_step_forward)
    }

    /// Captures the live `StateSlab` state of the bound runtime and appends a frame.
    pub fn record(
        &self,
        label: impl Into<String>,
        timestamp_ms: u64,
    ) -> Result<Option<usize>, SnapshotError> {
        let Some(raw) = self.with_runtime(ReactiveRuntime::dump_all_state) else {
            return Ok(None);
        };
        let idx = self
            .timeline
            .with_mut(|tl| tl.record_snapshot(label, timestamp_ms, raw))?;
        self.bump();
        Ok(Some(idx))
    }

    /// Records a checkpoint using an internal monotonic step counter when no wall clock is needed.
    pub fn record_checkpoint(
        &self,
        label: impl Into<String>,
    ) -> Result<Option<usize>, SnapshotError> {
        let ts = self.auto_clock.with_mut(|c| {
            *c = c.saturating_add(1);
            *c
        });
        self.record(label, ts)
    }

    /// Hydrates the live runtime to frame `index` in place.
    pub fn jump_to(&self, index: usize) -> Result<Option<HydrationReport>, SnapshotError> {
        let snap = self
            .timeline
            .with(|tl| tl.get(index).map(|f| f.snapshot.clone()));
        let Some(bytes) = snap else {
            return Ok(None);
        };
        let Some(res) = self.with_runtime(|rt| rt.hydrate_live_state_snapshot(&bytes)) else {
            return Ok(None);
        };
        let report = res?;
        // Sync cursor strictly after hydration succeeds.
        self.timeline.with_mut(|tl| {
            let _ = tl.set_cursor(index);
        });
        self.bump();
        Ok(Some(report))
    }

    /// Steps one frame backward and hydrates live signals in place.
    pub fn step_back(&self) -> Result<Option<HydrationReport>, SnapshotError> {
        let prev = self
            .timeline
            .with(|tl| tl.cursor().and_then(|c| c.checked_sub(1)));
        match prev {
            Some(idx) => self.jump_to(idx),
            None => Ok(None),
        }
    }

    /// Steps one frame forward and hydrates live signals in place.
    pub fn step_forward(&self) -> Result<Option<HydrationReport>, SnapshotError> {
        let next = self.timeline.with(|tl| {
            tl.cursor().and_then(|c| {
                let n = c.saturating_add(1);
                (n < tl.len()).then_some(n)
            })
        });
        match next {
            Some(idx) => self.jump_to(idx),
            None => Ok(None),
        }
    }

    /// Jumps to the newest frame and hydrates live signals in place.
    pub fn jump_to_latest(&self) -> Result<Option<HydrationReport>, SnapshotError> {
        let last = self.timeline.with(|tl| tl.len().checked_sub(1));
        match last {
            Some(idx) => self.jump_to(idx),
            None => Ok(None),
        }
    }

    /// Clears all recorded frames.
    pub fn clear(&self) {
        self.timeline.with_mut(TimeTravelTimeline::clear);
        self.bump();
    }

    /// Computes a deterministic binary slot diff between frames `from_index` and `to_index`.
    pub fn diff_between(
        &self,
        from_index: usize,
        to_index: usize,
    ) -> Result<Option<SnapshotDiff>, SnapshotError> {
        self.timeline
            .with(|tl| tl.diff_between(from_index, to_index))
    }

    /// Encodes the recorded timeline into binary `NVTT` bytes.
    pub fn encode_binary(&self) -> Result<Vec<u8>, CodecError> {
        self.timeline.with(TimeTravelTimeline::encode_binary)
    }

    /// Replaces the timeline from decoded binary `NVTT` bytes and optionally hydrates the active
    /// cursor frame onto the bound runtime.
    pub fn load_binary(&self, bytes: &[u8], hydrate_current: bool) -> Result<(), CodecError> {
        let decoded = TimeTravelTimeline::decode_binary(bytes)?;
        let active_snap = hydrate_current
            .then(|| decoded.current().map(|f| f.snapshot.clone()))
            .flatten();
        self.timeline.with_mut(|tl| *tl = decoded);
        if let Some(snap) = active_snap {
            let _ = self.with_runtime(|rt| rt.hydrate_live_state_snapshot(&snap));
        }
        self.bump();
        Ok(())
    }
}

fn inspector_button(
    id: Option<String>,
    label: &'static str,
    aria_label: &'static str,
    enabled: impl Fn() -> bool + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    let enabled = Rc::new(enabled);
    let en_inter = Rc::clone(&enabled);
    let en_style = Rc::clone(&enabled);
    let en_press = Rc::clone(&enabled);

    let mut btn = Node::new()
        .aria(AriaProps::new().role(AriaRole::Button).label(aria_label))
        .with(
            InteractionProps::new()
                .focusable(true)
                .tab_index(0i16)
                .disabled(move || !en_inter()),
        )
        .on_press(move |_| {
            if en_press() {
                on_press();
            }
        })
        .style(move || {
            let theme = use_theme();
            let is_enabled = en_style();
            let bg = theme.surface.subtle;
            with_pressable_states(
                TypedStyle::new()
                    .padding_xy(theme.spacing.sm, theme.spacing.xs)
                    .cursor(if is_enabled {
                        CursorKind::Pointer
                    } else {
                        CursorKind::Default
                    })
                    .surface(TypedSurfaceStyle {
                        background: bg,
                        border_width: 1.0,
                        border_color: theme.border.subtle,
                        border_radius: theme.radius.sm,
                        opacity: if is_enabled { 1.0 } else { 0.45 },
                        box_shadow: None,
                    })
                    .color(if is_enabled {
                        theme.text.primary
                    } else {
                        theme.text.tertiary
                    })
                    .font_size(theme.typography.label.size)
                    .font_weight(theme.typography.label.weight),
                &theme,
                bg,
                !is_enabled,
            )
        })
        .child(Text(label));
    if let Some(tid) = id {
        btn = btn.test_id(tid);
    }
    AnyView::new(btn)
}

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
        test_id
            .get()
            .map_or_else(|| "nv-time-travel".to_owned(), |t| t.as_ref().to_owned())
    });

    let btn_id = |suffix: &str| format!("{base_id}-{suffix}");
    let list_base = base_id.clone();
    let active_desc_base = base_id.clone();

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
                    let slots = timeline.with_timeline(|tl| {
                        tl.current().map_or(0, |f| f.summary.slot_count)
                    });
                    format!("{} ({cur}/{total} • {slots} slots)", title.get())
                })),
        )
        .child(inspector_button(
            Some(btn_id("record")),
            "Record",
            "Record state snapshot",
            || true,
            move || {
                let n = timeline.len() + 1;
                let _ = timeline.record_checkpoint(format!("Checkpoint #{n}"));
            },
        ))
        .child(inspector_button(
            Some(btn_id("back")),
            "Back",
            "Step backward one snapshot",
            move || timeline.can_step_back(),
            move || {
                let _ = timeline.step_back();
            },
        ))
        .child(inspector_button(
            Some(btn_id("forward")),
            "Forward",
            "Step forward one snapshot",
            move || timeline.can_step_forward(),
            move || {
                let _ = timeline.step_forward();
            },
        ))
        .child(inspector_button(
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
                    timeline.with_timeline(|tl| {
                        tl.current()
                            .map(|f| Cow::Owned(format!("{active_desc_base}-frame-{}", f.id)))
                    })
                }))),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .on_key(InteractionEvent::KeyDown, move |ev_cx| match ev_cx.event().key() {
            "ArrowUp" | "ArrowLeft" if timeline.can_step_back() => {
                ev_cx.prevent_default();
                let _ = timeline.step_back();
            }
            "ArrowDown" | "ArrowRight" if timeline.can_step_forward() => {
                ev_cx.prevent_default();
                let _ = timeline.step_forward();
            }
            "Home" if !timeline.is_empty() => {
                ev_cx.prevent_default();
                let _ = timeline.jump_to(0);
            }
            "End" if !timeline.is_empty() => {
                ev_cx.prevent_default();
                let _ = timeline.jump_to_latest();
            }
            _ => {}
        })
        .style(move || {
            let theme = use_theme();
            TypedStyle::new().flex_col().gap(theme.spacing.xs)
        })
        .child(ForKeyed::new(
            move || {
                timeline.with_timeline(|tl| {
                    tl.iter().map(|f: &TimeTravelFrame| f.id).collect::<Vec<u64>>()
                })
            },
            move |id: u64| {
                let row_id = format!("{list_base}-frame-{id}");
                let is_selected = move || {
                    timeline.with_timeline(|tl| tl.current().is_some_and(|f| f.id == id))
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
                        let found_idx = timeline.with_timeline(|tl| {
                            tl.iter().position(|f| f.id == id)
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
                            .font_weight(theme.typography.caption.weight)
                    })
                    .child(Text(move || {
                        timeline.with_timeline(|tl| {
                            tl.iter()
                                .enumerate()
                                .find(|(_, f)| f.id == id)
                                .map_or_else(String::new, |(idx, f)| {
                                    format!("#{idx} {} ({} Δ)", f.label, f.diff_from_prev.len())
                                })
                        })
                    }))
            },
        ));

    let diff_panel = Node::new()
        .test_id(format!("{base_id}-diff"))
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
            timeline.with_timeline(|tl| match tl.current() {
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
