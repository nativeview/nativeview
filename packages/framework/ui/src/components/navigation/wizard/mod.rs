//! Accessible styled multi-step [`Wizard`] composed directly over [`nativeview_primitives::wizard`]:
//! horizontal/vertical progress stepper with non-color cues (`✓` / number / `!` / `–` +
//! `aria-current="step"`), responsive compact header on `SizeClass::Compact`, direction-aware step
//! transition honoring RTL and `ReducedMotion`, validation error banner, and Back/Skip/Next/Submit
//! footer bar.

pub use crate::parts::wizard::WizardOrientation;
pub use nativeview_primitives::wizard::{
    StepStatus, ValidationTicket, WizardDirection, WizardHandle, WizardMode, WizardState,
    WizardStep, WizardValidationResult, use_wizard,
};

use std::borrow::Cow;

use nativeview_abi::FlexDirection;
use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_reactive::{Callback, LocalSignal, Memo, StoredValue, create_effect, untrack};
use nativeview_style::{StyleSpec, TypedStyle, tw};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_view::{
    AnyView, AriaProps, KeyedRemount, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    TextProp, View, component, use_frame_loop, use_style_env,
};

use crate::components::layout::Separator;
use crate::parts::standard::action_button;
use crate::parts::wizard::{build_compact_header, build_stepper_nav, is_compact_size};
use crate::parts::{use_instance_id, use_is_rtl};
use crate::theme::use_theme;

/// Accessible multi-step [`Wizard`] with horizontal/vertical progress stepper, non-color status
/// indicators (`✓` / number / `!` / `–`), `aria-current="step"`, responsive compact header,
/// direction-aware step transition honoring RTL and `ReducedMotion`, validation error alert, and
/// Back/Skip/Next/Submit footer bar.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Wizard(
    /// Step descriptors defining the wizard sequence.
    steps: Prop<Vec<WizardStep>>,
    /// Linear (default) or NonLinear jump policy.
    #[prop(default)]
    mode: WizardMode,
    /// Stepper orientation (`Horizontal` or `Vertical`).
    #[prop(default)]
    orientation: Prop<WizardOrientation>,
    /// Optional external [`WizardHandle`] for imperative/async control.
    #[prop(optional)]
    handle: Option<WizardHandle>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = "Back")] back_label: TextProp,
    #[prop(default = "Next")] next_label: TextProp,
    #[prop(default = "Finish")] submit_label: TextProp,
    #[prop(default = "Skip")] skip_label: TextProp,
    #[prop(default = "Checking...")] validating_label: TextProp,
    /// Optional synchronous validation guard invoked before advancing (`(step_index, step_id)`).
    #[prop(optional, strip_option, into)]
    on_validate: Option<Callback<(usize, String), WizardValidationResult>>,
    /// Fired whenever the active step changes (`(new_index, direction)`).
    #[prop(optional, strip_option, into)]
    on_step_change: Option<Callback<(usize, WizardDirection)>>,
    /// Fired when the final step passes validation and completes the wizard.
    #[prop(optional, strip_option, into)]
    on_complete: Option<Callback<()>>,
    /// Renders the body content for `(step_index, step)`.
    #[prop(into)]
    render_step: Callback<(usize, WizardStep), AnyView>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "Multi-step wizard")] accessibility_label: TextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let steps_copy = steps.into_copy();
    let orient_copy = orientation.into_copy();
    let dir_copy = direction.into_copy();
    let back_copy = back_label.into_copy();
    let next_copy = next_label.into_copy();
    let submit_copy = submit_label.into_copy();
    let skip_copy = skip_label.into_copy();
    let validating_copy = validating_label.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let wizard = handle.unwrap_or_else(|| {
        let initial = untrack(|| steps_copy.get());
        use_wizard(initial, mode)
    });

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-wizard", tid_init.as_deref());

    // Sync reactive `steps` updates into `WizardState::set_steps` (skipping initial mount so an
    // external handle's state is preserved unless `steps` actually changes).
    let steps_sync_init = StoredValue::new(true);
    create_effect(move || {
        let next_steps = steps_copy.get();
        if steps_sync_init.try_with(|v| *v).unwrap_or(false) {
            let _ = steps_sync_init.try_set(false);
            return;
        }
        let _ = wizard.write(|s| s.set_steps(next_steps));
    });

    // Key both the mounted panel and transition notifications by the stable step identity.
    let active_id = Memo::new(move || {
        wizard
            .with(|s| s.current_step().map(|step| step.id.clone()))
            .flatten()
    });
    let previous = StoredValue::new(untrack(|| active_id.get()));
    let progress = LocalSignal::new(1.0f32);
    let duration = StoredValue::new(0.0f32);
    let frames = use_frame_loop(move |dt| {
        let next = (progress.peek() + dt / duration.get()).min(1.0);
        progress.set(next);
        next < 1.0
    });
    create_effect(move || {
        let id = active_id.get();
        let changed = previous.try_with(|old| *old != id).unwrap_or(false);
        let reduced = use_trait::<ReducedMotion>() || use_style_env().reduced_motion;
        let seconds = f32::from(use_theme().motion.base_ms) / 1000.0;
        if reduced || seconds == 0.0 || id.is_none() {
            frames.stop();
            progress.set_if_changed(1.0);
        } else if changed {
            duration.set(seconds);
            progress.set(0.0);
            frames.start();
        }
        if changed {
            let active = id.is_some();
            let _ = previous.try_set(id);
            if active && let Some(cb) = on_step_change {
                let _ = untrack(|| cb.try_call((wizard.current_index(), wizard.direction())));
            }
        }
    });

    // Notify caller when `is_completed()` transitions `false -> true` (covering sync Next,
    // optional Skip on the final step, and async `validate_and_advance_async` alike).
    let completed_memo = Memo::new(move || wizard.is_completed());
    let prev_completed = StoredValue::new(untrack(|| wizard.is_completed()));
    create_effect(move || {
        let now = completed_memo.get();
        let was = prev_completed.try_with(|v| *v).unwrap_or(false);
        let _ = prev_completed.try_set(now);
        if now
            && !was
            && let Some(cb) = on_complete
        {
            let _ = cb.try_call(());
        }
    });

    let compact_header = build_compact_header(wizard, &base_id);
    let stepper_nav = build_stepper_nav(wizard, &base_id, orient_copy, dir_copy);

    // Direction-aware active step content panel honoring RTL and ReducedMotion (skips rendering
    // when `steps` is empty so `render_step` never receives a fabricated empty `WizardStep`).
    let panel_tid = format!("{base_id}-panel");
    let has_steps = Memo::new(move || wizard.with(|s| !s.is_empty()).unwrap_or(false));
    let step_panel = Node::new()
        .test_id(panel_tid)
        .data_slot("wizard-panel")
        .with(crate::parts::html_data_attrs_mod(move || {
            vec![(
                String::from("direction"),
                wizard.direction().as_str().to_owned(),
            )]
        }))
        .style(move || {
            let mut style = TypedStyle::col().flex_1().min_width_px(0.0);
            let t = progress.get();
            if t < 1.0 {
                let theme = use_theme();
                let forward = wizard.direction() == WizardDirection::Forward;
                let sign = if forward == use_is_rtl(dir_copy.get()) {
                    -1.0
                } else {
                    1.0
                };
                let eased = theme.motion.ease_out.evaluate(t);
                style = style
                    .translate_x(sign * theme.spacing.lg * (1.0 - eased))
                    .opacity(eased);
            }
            style
        })
        .child(Show::new(
            move || has_steps.get(),
            move || {
                // By id, so a step added in front of the active one does not drop its input.
                KeyedRemount::new(
                    move || active_id.get(),
                    move |_: &Option<String>| {
                        let active = untrack(|| {
                            wizard.with(|s| Some((s.current_index(), s.current_step()?.clone())))
                        })
                        .flatten();
                        active
                            .and_then(|step| render_step.try_call(step))
                            .unwrap_or_else(AnyView::empty)
                    },
                )
            },
        ));

    // Validation error banner
    let err_tid = format!("{base_id}-error");
    let error_banner = Show::new(
        move || wizard.with(|s| s.error().is_some()).unwrap_or(false),
        move || {
            let tid = err_tid.clone();
            Node::new()
                .test_id(tid)
                .data_slot("wizard-error")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Alert)
                        .live(AriaLive::Assertive),
                )
                .class(tw!("px-3 py-2 rounded-md border border-destructive-text bg-destructive-subtle text-sm font-medium text-destructive-text"))
                .child(Text(move || {
                    wizard
                        .with(|s| s.error().map(ToOwned::to_owned))
                        .flatten()
                        .unwrap_or_default()
                }))
        },
    );

    // Footer bar (Back / Skip / Next or Submit)
    let can_back = Memo::new(move || wizard.with(WizardState::can_go_back).unwrap_or(false));
    let can_advance = Memo::new(move || wizard.with(WizardState::can_advance).unwrap_or(false));
    let can_skip = Memo::new(move || {
        wizard
            .with(|s| {
                !s.is_validating()
                    && s.current_step()
                        .is_some_and(|st| st.optional && !st.disabled)
            })
            .unwrap_or(false)
    });
    let is_last = Memo::new(move || wizard.with(WizardState::is_last).unwrap_or(false));
    let is_validating = Memo::new(move || wizard.is_validating());

    let back_btn = action_button(
        format!("{base_id}-back"),
        "wizard-back",
        OptTextProp::default(),
        Prop::Derived(Box::new(move || !can_back.get())),
        tw!(
            "min-h-9 px-4 py-2 flex flex-row items-center justify-center rounded-md border border-border bg-surface text-sm font-semibold text-foreground cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-45 disabled:cursor-not-allowed"
        ),
        ModifierList::new(),
        move || {
            wizard.back();
        },
        AnyView::new(Text(move || back_copy.get())),
    );

    let skip_tid = format!("{base_id}-skip");
    let skip_btn = Show::new(
        move || can_skip.get(),
        move || {
            action_button(
                skip_tid.clone(),
                "wizard-skip",
                OptTextProp::default(),
                Prop::Derived(Box::new(move || !can_skip.get())),
                tw!(
                    "min-h-9 px-3 py-2 flex flex-row items-center justify-center rounded-md border border-transparent bg-transparent text-sm font-medium text-muted-foreground cursor-pointer hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
                ),
                ModifierList::new(),
                move || {
                    wizard.skip_current();
                },
                AnyView::new(Text(move || skip_copy.get())),
            )
        },
    );

    let trigger_next = move || {
        let _ = wizard.advance_with(|step, idx| {
            if let Some(cb) = on_validate {
                cb.try_call((idx, step.id.clone()))
                    .unwrap_or(WizardValidationResult::Valid)
            } else {
                WizardValidationResult::Valid
            }
        });
    };

    let next_btn = action_button(
        format!("{base_id}-next"),
        "wizard-next",
        OptTextProp::default(),
        Prop::Derived(Box::new(move || !can_advance.get())),
        tw!(
            "min-h-9 px-4 py-2 flex flex-row items-center justify-center rounded-md border border-primary bg-primary text-sm font-semibold text-primary-foreground cursor-pointer hover:bg-primary/90 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50 disabled:cursor-not-allowed"
        ),
        ModifierList::new(),
        trigger_next,
        AnyView::new(Text(move || {
            if is_validating.get() {
                validating_copy.get()
            } else if is_last.get() {
                submit_copy.get()
            } else {
                next_copy.get()
            }
        })),
    );

    let footer = Node::new()
        .test_id(format!("{base_id}-footer"))
        .data_slot("wizard-footer")
        .class(tw!("flex flex-row items-center justify-between gap-2 pt-2"))
        .child(back_btn)
        .child(
            Node::new()
                .class(tw!("flex flex-row items-center gap-2"))
                .child(skip_btn)
                .child(next_btn),
        );

    let body_section = Node::new()
        .class(tw!("flex flex-col flex-1 min-w-0 gap-3"))
        .child(step_panel)
        .child(error_banner)
        .child(Separator::builder().build())
        .child(footer);

    Node::new()
        .test_id(base_id)
        .data_slot("wizard")
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(OptTextProp::Derived(Box::new(move || Some(a11y_copy.get())))),
        )
        .class(move || {
            tw!("flex w-full min-w-0 p-4 gap-4 rounded-lg bg-surface text-foreground border hc:border-2 border-border")
                .merge(class_copy.get())
        })
        .style(move || {
            let vertical =
                orient_copy.get() == WizardOrientation::Vertical && !is_compact_size();
            let mut st = TypedStyle::new().flex_direction(if vertical {
                FlexDirection::Row
            } else {
                FlexDirection::Column
            });
            if let Some(d) = dir_copy.get() {
                st = st.direction(d);
            }
            st.merge_opt(nv_style_copy.get().as_ref())
        })
        .with(with)
        .child(compact_header)
        .child(stepper_nav)
        .child(body_section)
}
