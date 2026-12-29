//! Compact header and horizontal/vertical progress stepper sub-builders for [`super::Wizard`].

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

use super::WizardOrientation;
use crate::parts::{InteractionProps, use_is_rtl};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

#[inline]
pub fn is_compact_size() -> bool {
    matches!(use_trait::<SizeClass>(), SizeClass::Compact)
}

#[inline]
pub fn step_badge_glyph(index: usize, status: StepStatus) -> Cow<'static, str> {
    match status {
        StepStatus::Complete => Cow::Borrowed("\u{2713}"),
        StepStatus::Error => Cow::Borrowed("!"),
        StepStatus::Skipped => Cow::Borrowed("\u{2013}"),
        StepStatus::Current | StepStatus::Pending => Cow::Owned((index + 1).to_string()),
    }
}

/// Builds the responsive compact header (`"Step X of Y"` + progress bar) shown on `SizeClass::Compact`.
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
                                    let total = s.len().max(1);
                                    let cur = (s.current_index() + 1).min(total);
                                    format!("Step {cur} of {total}")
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
                                        let total = s.len().max(1) as f32;
                                        if s.is_completed() {
                                            1.0
                                        } else {
                                            ((s.current_index() + 1) as f32 / total).clamp(0.0, 1.0)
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

/// Builds the full horizontal/vertical progress stepper navigation with non-color cues and
/// `aria-current="step"`.
pub fn build_stepper_nav(
    wizard: WizardHandle,
    base_id: &str,
    orient_copy: CopyProp<WizardOrientation>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
) -> impl View + use<> {
    let base_id_steps = base_id.to_owned();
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
                        let idx = entry_sig.peek().0;
                        let step_tid = format!("{bid}-step-{idx}");
                        let is_current = Memo::new(move || wizard.current_index() == idx);
                        let status_memo = Memo::new(move || entry_sig.with(|(_, st)| st.status));
                        let disabled_memo =
                            Memo::new(move || entry_sig.with(|(_, st)| st.disabled));
                        let jumpable = Memo::new(move || {
                            wizard.with(|s| s.can_jump_to(idx)).unwrap_or(false)
                        });
                        Node::new()
                            .test_id(step_tid)
                            .data_slot("wizard-step")
                            .aria(
                                AriaProps::new()
                                    .role(AriaRole::Button)
                                    .label(OptTextProp::Derived(Box::new(move || {
                                        Some(Cow::Owned(entry_sig.with(|(_, st)| st.title.clone())))
                                    })))
                                    .current(move || {
                                        is_current.get().then_some(AriaCurrent::Step)
                                    }),
                            )
                            .with(
                                InteractionProps::new()
                                    .disabled(move || disabled_memo.get())
                                    .focusable(move || !disabled_memo.get())
                                    .tab_index(move || {
                                        if is_current.get() {
                                            Some(0i16)
                                        } else {
                                            Some(-1i16)
                                        }
                                    }),
                            )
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
                                match ev.key() {
                                    "Enter" | " " => {
                                        cx.stop_propagation();
                                        let _ = wizard.jump_to(idx);
                                    }
                                    "ArrowRight" if !vertical => {
                                        cx.stop_propagation();
                                        let target = if rtl {
                                            idx.saturating_sub(1)
                                        } else {
                                            idx + 1
                                        };
                                        let _ = wizard.jump_to(target);
                                    }
                                    "ArrowLeft" if !vertical => {
                                        cx.stop_propagation();
                                        let target = if rtl {
                                            idx + 1
                                        } else {
                                            idx.saturating_sub(1)
                                        };
                                        let _ = wizard.jump_to(target);
                                    }
                                    "ArrowDown" if vertical => {
                                        cx.stop_propagation();
                                        let _ = wizard.jump_to(idx + 1);
                                    }
                                    "ArrowUp" if vertical => {
                                        cx.stop_propagation();
                                        let _ = wizard.jump_to(idx.saturating_sub(1));
                                    }
                                    _ => {}
                                }
                            })
                            .child(
                                Node::new()
                                    .data_slot("wizard-step-indicator")
                                    .style(move || {
                                        let theme = use_theme();
                                        let st = status_memo.get();
                                        let (bg, border) = match st {
                                            StepStatus::Complete => (
                                                theme.status.success.solid,
                                                theme.status.success.solid,
                                            ),
                                            StepStatus::Current => (
                                                theme.status.accent.solid,
                                                theme.status.accent.solid,
                                            ),
                                            StepStatus::Error => (
                                                theme.status.danger.solid,
                                                theme.status.danger.solid,
                                            ),
                                            StepStatus::Skipped => (
                                                theme.surface.subtle,
                                                theme.border.strong,
                                            ),
                                            StepStatus::Pending => (
                                                theme.surface.base,
                                                theme.border.strong,
                                            ),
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
                                                let color = match status_memo.get() {
                                                    StepStatus::Complete => {
                                                        theme.status.success.on_solid
                                                    }
                                                    StepStatus::Current => {
                                                        theme.status.accent.on_solid
                                                    }
                                                    StepStatus::Error => {
                                                        theme.status.danger.on_solid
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
                                        Text(move || entry_sig.with(|(_, st)| st.title.clone()))
                                            .style(move || {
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
                                            }),
                                    )
                                    .child(Show::new(
                                        move || entry_sig.with(|(_, st)| st.description.is_some()),
                                        move || {
                                            Text(move || {
                                                entry_sig.with(|(_, st)| {
                                                    st.description.clone().unwrap_or_default()
                                                })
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
