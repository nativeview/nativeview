//! Public compact header, horizontal/vertical progress stepper, and orientation type backing
//! [`crate::Wizard`].

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{SizeClass, use_trait};
use nativeview_primitives::is_ime_composition_event;
use nativeview_primitives::wizard::{StepStatus, WizardHandle, WizardStep};
use nativeview_reactive::{CopyProp, Memo, ReadSignal, untrack};
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaCurrent, AriaRole, CursorKind, TextAlign};
use nativeview_view::{AriaProps, For, Node, OptTextProp, Prop, Show, Text, View};

use crate::parts::{InteractionProps, RovingFocusRequest, use_is_rtl};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Stepper layout orientation for [`crate::Wizard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WizardOrientation {
    /// Horizontal stepper header above the active step panel (default).
    #[default]
    Horizontal,
    /// Vertical stepper rail beside the active step panel.
    Vertical,
}

/// Returns `true` when the ambient viewport [`SizeClass`] is `Compact`.
#[inline]
#[must_use]
pub fn is_compact_size() -> bool {
    matches!(use_trait::<SizeClass>(), SizeClass::Compact)
}

/// Resolves the non-color badge glyph (`✓`, `!`, `–`, or 1-based step number) for a wizard step.
#[inline]
#[must_use]
pub fn step_badge_glyph(index: usize, status: StepStatus) -> Cow<'static, str> {
    match status {
        StepStatus::Complete => Cow::Borrowed("\u{2713}"),
        StepStatus::Error => Cow::Borrowed("!"),
        StepStatus::Skipped => Cow::Borrowed("\u{2013}"),
        StepStatus::Current | StepStatus::Pending => Cow::Owned((index + 1).to_string()),
    }
}

/// Builds the responsive compact header (`"Step X of Y"` + progress bar) shown on
/// `SizeClass::Compact` (gracefully rendering `"No steps"` and `0%` width when `steps` is empty).
pub fn build_compact_header(wizard: WizardHandle, base_id: &str) -> impl View + use<> {
    let compact_tid = format!("{base_id}-compact-header");
    Show::new(is_compact_size, move || {
        let tid = compact_tid.clone();
        Node::new()
            .test_id(tid)
            .data_slot("wizard-compact-header")
            .class(tw!("flex flex-col gap-1.5 w-full min-w-0"))
            .child(
                Node::new()
                    .class(tw!("flex flex-row items-center justify-between gap-2"))
                    .child(
                        Text(move || {
                            wizard
                                .with(|s| {
                                    if s.is_empty() {
                                        String::from("No steps")
                                    } else {
                                        let total = s.len();
                                        let cur = (s.current_index() + 1).min(total);
                                        format!("Step {cur} of {total}")
                                    }
                                })
                                .unwrap_or_default()
                        })
                        .class(tw!("text-xs font-semibold text-muted-foreground")),
                    )
                    .child(
                        Text(move || {
                            wizard
                                .with(|s| {
                                    s.current_step()
                                        .map(|st| st.title.clone())
                                        .unwrap_or_default()
                                })
                                .unwrap_or_default()
                        })
                        .class(tw!("text-sm font-semibold text-foreground truncate")),
                    ),
            )
            .child(
                Node::new()
                    .data_slot("wizard-progress-track")
                    .class(tw!("w-full h-1.5 rounded-full bg-subtle overflow-hidden"))
                    .child(
                        Node::new()
                            .data_slot("wizard-progress-fill")
                            .style(move || {
                                let theme = use_theme();
                                let ratio = wizard
                                    .with(|s| {
                                        if s.is_empty() {
                                            0.0
                                        } else if s.is_completed() {
                                            1.0
                                        } else {
                                            ((s.current_index() + 1) as f32 / s.len() as f32)
                                                .clamp(0.0, 1.0)
                                        }
                                    })
                                    .unwrap_or(0.0);
                                TypedStyle::new()
                                    .height_pct(100.0)
                                    .width_pct(ratio * 100.0)
                                    .bg(theme.status.accent.solid)
                                    .radius(theme.radius.full)
                            }),
                    ),
            )
    })
}

/// Builds the full horizontal/vertical progress stepper navigation with non-color cues,
/// `aria-current="step"`, `aria-disabled` on non-jumpable future steps in `Linear` mode,
/// `next_enabled_after` / `prev_enabled_before` / `Home` / `End` keyboard navigation, and
/// focus that follows the active step while the keyboard moves it.
pub fn build_stepper_nav(
    wizard: WizardHandle,
    base_id: &str,
    orient_copy: CopyProp<WizardOrientation>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
) -> impl View + use<> {
    let base_id_steps = base_id.to_owned();
    let step_focus = RovingFocusRequest::new();
    Show::new(
        move || !is_compact_size(),
        move || {
            let nav_tid = format!("{base_id_steps}-stepper");
            let bid = base_id_steps.clone();
            let step_list_prop = Prop::Derived(Box::new(move || {
                wizard
                    .with(|s| {
                        s.steps()
                            .iter()
                            .enumerate()
                            .map(|(idx, step)| (idx, step.clone()))
                            .collect::<Vec<(usize, WizardStep)>>()
                    })
                    .unwrap_or_default()
            }));
            Node::new()
                .test_id(nav_tid)
                .data_slot("wizard-stepper")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Navigation)
                        .label("Progress steps"),
                )
                .style(move || {
                    let theme = use_theme();
                    let vertical = orient_copy.get() == WizardOrientation::Vertical;
                    TypedStyle::new()
                        .flex_direction(if vertical {
                            FlexDirection::Column
                        } else {
                            FlexDirection::Row
                        })
                        .align_items(if vertical {
                            FlexAlign::Stretch
                        } else {
                            FlexAlign::Center
                        })
                        .gap(theme.spacing.sm)
                        .flex_shrink(0.0)
                })
                .child(For::new(
                    step_list_prop,
                    |(idx, step)| (*idx, step.id.clone()),
                    move |entry_sig: ReadSignal<(usize, WizardStep)>| {
                        let idx = untrack(|| entry_sig.try_with(|(i, _)| *i)).unwrap_or(0);
                        let step_tid = format!("{bid}-step-{idx}");
                        let is_current = Memo::new(move || wizard.current_index() == idx);
                        let status_memo = Memo::new(move || {
                            entry_sig
                                .try_with(|(_, st)| st.status)
                                .unwrap_or(StepStatus::Pending)
                        });
                        let disabled_memo = Memo::new(move || {
                            entry_sig.try_with(|(_, st)| st.disabled).unwrap_or(false)
                        });
                        let jumpable =
                            Memo::new(move || wizard.with(|s| s.can_jump_to(idx)).unwrap_or(false));
                        let aria_disabled = Memo::new(move || {
                            disabled_memo.get() || (!is_current.get() && !jumpable.get())
                        });
                        Node::new()
                            .test_id(step_tid)
                            .data_slot("wizard-step")
                            .aria(
                                AriaProps::new()
                                    .role(AriaRole::Button)
                                    .label(OptTextProp::Derived(Box::new(move || {
                                        entry_sig
                                            .try_with(|(_, st)| {
                                                let status = match st.status {
                                                    StepStatus::Complete => "Complete",
                                                    StepStatus::Error => "Error",
                                                    StepStatus::Skipped => "Skipped",
                                                    _ => return Cow::Owned(st.title.clone()),
                                                };
                                                Cow::Owned(format!("{}, {status}", st.title))
                                            })
                                            .ok()
                                    })))
                                    .current(move || is_current.get().then_some(AriaCurrent::Step)),
                            )
                            .with(
                                InteractionProps::new()
                                    .disabled(move || aria_disabled.get())
                                    .focusable(move || !disabled_memo.get())
                                    .tab_index(move || {
                                        if is_current.get() {
                                            Some(0i16)
                                        } else {
                                            Some(-1i16)
                                        }
                                    }),
                            )
                            .with(step_focus.follow(move || is_current.get()))
                            .style(move || {
                                let theme = use_theme();
                                let cur = is_current.get();
                                let can_jump = jumpable.get();
                                let dis = disabled_memo.get();
                                TypedStyle::row()
                                    .align_items(FlexAlign::Center)
                                    .gap(theme.spacing.sm)
                                    .padding_xy(theme.spacing.sm, theme.spacing.xs)
                                    .cursor(if dis {
                                        CursorKind::NotAllowed
                                    } else if can_jump || cur {
                                        CursorKind::Pointer
                                    } else {
                                        CursorKind::Default
                                    })
                                    .surface(TypedSurfaceStyle {
                                        background: if cur {
                                            theme.status.accent.subtle
                                        } else {
                                            ColorRgba::TRANSPARENT
                                        },
                                        border_width: 1.0,
                                        border_color: if cur {
                                            theme.border.focus
                                        } else {
                                            ColorRgba::TRANSPARENT
                                        },
                                        border_radius: theme.radius.md,
                                        opacity: if dis { 0.45 } else { 1.0 },
                                        box_shadow: None,
                                    })
                            })
                            .on_press(move |_| {
                                let _ = wizard.jump_to(idx);
                            })
                            .on_key(InteractionEvent::KeyDown, move |cx| {
                                let ev = cx.event();
                                if is_ime_composition_event(ev) {
                                    return;
                                }
                                let rtl = untrack(|| use_is_rtl(dir_copy.get()));
                                let vertical =
                                    untrack(|| orient_copy.get()) == WizardOrientation::Vertical;
                                let target = untrack(|| {
                                    wizard.with(|s| {
                                        let cur = s.current_index();
                                        let first_enabled =
                                            s.steps().iter().position(|st| !st.disabled);
                                        let last_enabled =
                                            s.steps().iter().rposition(|st| !st.disabled);
                                        match ev.key() {
                                            "Enter" | " " => Some(idx),
                                            "Home" => first_enabled,
                                            "End" => last_enabled,
                                            "ArrowRight" if !vertical => {
                                                if rtl {
                                                    s.prev_enabled_before(cur)
                                                } else {
                                                    s.next_enabled_after(cur)
                                                }
                                            }
                                            "ArrowLeft" if !vertical => {
                                                if rtl {
                                                    s.next_enabled_after(cur)
                                                } else {
                                                    s.prev_enabled_before(cur)
                                                }
                                            }
                                            "ArrowDown" if vertical => s.next_enabled_after(cur),
                                            "ArrowUp" if vertical => s.prev_enabled_before(cur),
                                            _ => None,
                                        }
                                    })
                                })
                                .flatten();
                                if let Some(t) = target {
                                    cx.prevent_default();
                                    cx.stop_propagation();
                                    if wizard.jump_to(t) {
                                        step_focus.request();
                                    }
                                }
                            })
                            .child(
                                Node::new()
                                    .data_slot("wizard-step-indicator")
                                    .style(move || {
                                        let theme = use_theme();
                                        let st = status_memo.get();
                                        let cur = is_current.get();
                                        let (bg, border) = match st {
                                            StepStatus::Complete => (
                                                theme.status.success.solid,
                                                theme.status.success.solid,
                                            ),
                                            StepStatus::Error => (
                                                theme.status.danger.solid,
                                                theme.status.danger.solid,
                                            ),
                                            StepStatus::Current => (
                                                theme.status.accent.solid,
                                                theme.status.accent.solid,
                                            ),
                                            StepStatus::Skipped if !cur => {
                                                (theme.surface.subtle, theme.border.strong)
                                            }
                                            StepStatus::Skipped => (
                                                theme.status.accent.solid,
                                                theme.status.accent.solid,
                                            ),
                                            StepStatus::Pending if cur => (
                                                theme.status.accent.solid,
                                                theme.status.accent.solid,
                                            ),
                                            StepStatus::Pending => {
                                                (theme.surface.base, theme.border.strong)
                                            }
                                        };
                                        let dim = theme.scaled_control_px(26.0);
                                        TypedStyle::row()
                                            .align_items(FlexAlign::Center)
                                            .justify_content(FlexJustify::Center)
                                            .flex_shrink(0.0)
                                            .width_px(dim)
                                            .height_px(dim)
                                            .surface(TypedSurfaceStyle {
                                                background: bg,
                                                border_width: 1.0,
                                                border_color: border,
                                                border_radius: theme.radius.full,
                                                opacity: 1.0,
                                                box_shadow: None,
                                            })
                                    })
                                    .child(
                                        Text(move || step_badge_glyph(idx, status_memo.get()))
                                            .style(move || {
                                                let theme = use_theme();
                                                let cur = is_current.get();
                                                let color = match status_memo.get() {
                                                    StepStatus::Complete => {
                                                        theme.status.success.on_solid
                                                    }
                                                    StepStatus::Error => {
                                                        theme.status.danger.on_solid
                                                    }
                                                    StepStatus::Current => {
                                                        theme.status.accent.on_solid
                                                    }
                                                    StepStatus::Skipped | StepStatus::Pending
                                                        if cur =>
                                                    {
                                                        theme.status.accent.on_solid
                                                    }
                                                    StepStatus::Skipped | StepStatus::Pending => {
                                                        theme.text.primary
                                                    }
                                                };
                                                TypedStyle::new().text_style(TypedTextStyle {
                                                    color,
                                                    font_size: theme.typography.caption.size,
                                                    font_weight: 700,
                                                    text_align: TextAlign::Center,
                                                    opacity: 1.0,
                                                })
                                            }),
                                    ),
                            )
                            .child(
                                Node::new()
                                    .class(tw!("flex flex-col min-w-0"))
                                    .child(
                                        Text(move || {
                                            entry_sig
                                                .try_with(|(_, st)| st.title.clone())
                                                .unwrap_or_default()
                                        })
                                        .style(
                                            move || {
                                                let theme = use_theme();
                                                let cur = is_current.get();
                                                TypedStyle::new().text_style(TypedTextStyle {
                                                    color: if cur {
                                                        theme.text.primary
                                                    } else {
                                                        theme.text.secondary
                                                    },
                                                    font_size: theme.typography.ui.size,
                                                    font_weight: if cur { 600 } else { 500 },
                                                    text_align: TextAlign::Start,
                                                    opacity: 1.0,
                                                })
                                            },
                                        ),
                                    )
                                    .child(Show::new(
                                        move || {
                                            entry_sig
                                                .try_with(|(_, st)| st.description.is_some())
                                                .unwrap_or(false)
                                        },
                                        move || {
                                            Text(move || {
                                                entry_sig
                                                    .try_with(|(_, st)| {
                                                        st.description.clone().unwrap_or_default()
                                                    })
                                                    .unwrap_or_default()
                                            })
                                            .class(tw!("text-xs text-muted-foreground"))
                                        },
                                    )),
                            )
                    },
                ))
        },
    )
}
