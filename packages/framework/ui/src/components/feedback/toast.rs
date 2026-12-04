//! Accessible toast notification queue (`ToastProvider`, `use_toast`, `ToastController`,
//! `ToastViewport`) with `accessibilityRole="status"` and `ariaLive="polite" | "assertive"`.

use nativeview_abi::{Dimension, FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, SizeClass};
use nativeview_reactive::{provide_context, try_use_context, untrack, LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaLive, AriaRole, FlexWrap, OverflowWrap, TextAlign};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_view::{component, AnyView, AriaProps, For, Node, OptTextProp, Show, Text, View};

use crate::components::html_tables::{html_popover_mod, OverlaySpec};
use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::components::roles::toast_tone;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer};

/// Visual severity for a toast item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastVariant {
    #[default]
    Info,
    Success,
    Warning,
    Danger,
}

/// ARIA live region politeness level for a toast item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastLive {
    #[default]
    Polite,
    Assertive,
}

impl ToastLive {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Polite => "polite",
            Self::Assertive => "assertive",
        }
    }

}

/// Options used to enqueue a toast notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastOptions {
    pub title: String,
    pub description: Option<String>,
    pub variant: ToastVariant,
    pub live: Option<ToastLive>,
    /// Auto-dismiss duration in milliseconds (`None` = sticky until dismissed).
    pub duration_ms: Option<u64>,
}

impl ToastOptions {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: None,
            variant: ToastVariant::Info,
            live: None,
            duration_ms: Some(4_000),
        }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn with_variant(mut self, variant: ToastVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn with_live(mut self, live: ToastLive) -> Self {
        self.live = Some(live);
        self
    }

    pub fn with_duration_ms(mut self, duration_ms: Option<u64>) -> Self {
        self.duration_ms = duration_ms;
        self
    }
}

/// Active toast entry stored in [`ToastQueue`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastItem {
    pub id: u64,
    pub title: String,
    pub description: Option<String>,
    pub variant: ToastVariant,
    pub live: ToastLive,
    pub duration_ms: Option<u64>,
    pub elapsed_ms: u64,
}

/// Pure, deterministic toast queue state machine supporting enqueue, dismiss, clear, and tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastQueue {
    next_id: u64,
    max_visible: usize,
    items: Vec<ToastItem>,
}

impl Default for ToastQueue {
    fn default() -> Self {
        Self::new(5)
    }
}

impl ToastQueue {
    pub fn new(max_visible: usize) -> Self {
        Self {
            next_id: 1,
            max_visible: max_visible.max(1),
            items: Vec::new(),
        }
    }

    pub fn items(&self) -> &[ToastItem] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Enqueues a toast and returns its monotonic ID. Drops oldest entries beyond `max_visible`.
    pub fn push(&mut self, opts: ToastOptions) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let live = opts.live.unwrap_or(match opts.variant {
            ToastVariant::Danger => ToastLive::Assertive,
            ToastVariant::Info | ToastVariant::Success | ToastVariant::Warning => ToastLive::Polite,
        });
        self.items.push(ToastItem {
            id,
            title: opts.title,
            description: opts.description,
            variant: opts.variant,
            live,
            duration_ms: opts.duration_ms,
            elapsed_ms: 0,
        });
        while self.items.len() > self.max_visible {
            self.items.remove(0);
        }
        id
    }

    /// Dismisses a toast by ID, returning `true` if removed.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|t| t.id != id);
        self.items.len() != before
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Advances elapsed time by `delta_ms` and removes expired toasts, returning dismissed IDs.
    pub fn tick(&mut self, delta_ms: u64) -> Vec<u64> {
        let mut expired = Vec::new();
        self.items.retain_mut(|item| {
            item.elapsed_ms = item.elapsed_ms.saturating_add(delta_ms);
            if let Some(limit) = item.duration_ms
                && item.elapsed_ms >= limit
            {
                expired.push(item.id);
                false
            } else {
                true
            }
        });
        expired
    }
}

/// Imperative handle returned by [`use_toast()`] to push, dismiss, and tick notifications.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ToastController {
    queue: LocalSignal<ToastQueue>,
}

impl ToastController {
    pub fn push(&self, opts: ToastOptions) -> u64 {
        self.queue.with_mut(|q| q.push(opts))
    }

    pub fn info(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Info))
    }

    pub fn success(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Success))
    }

    pub fn warning(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Warning))
    }

    pub fn danger(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Danger))
    }

    pub fn dismiss(&self, id: u64) -> bool {
        self.queue.with_mut(|q| q.dismiss(id))
    }

    pub fn clear(&self) {
        self.queue.with_mut(|q| q.clear());
    }

    pub fn tick(&self, delta_ms: u64) -> Vec<u64> {
        self.queue.with_mut(|q| q.tick(delta_ms))
    }

    pub fn items(&self) -> Vec<ToastItem> {
        self.queue.with(|q| q.items().to_vec())
    }

    pub fn len(&self) -> usize {
        self.queue.with(|q| q.len())
    }

    pub fn is_empty(&self) -> bool {
        self.queue.with(|q| q.is_empty())
    }
}

/// Provides a [`ToastController`] context and optionally renders [`ToastViewport`].
#[component]
pub fn ToastProvider(
    #[prop(default = 5)] max_visible: usize,
    #[prop(default = true)] render_viewport: bool,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let queue = LocalSignal::new(ToastQueue::new(max_visible));
    provide_context(ToastController { queue });

    let viewport = if render_viewport {
        Some(ToastViewport::builder().test_id(test_id).build())
    } else {
        None
    };

    (children, viewport)
}

/// Returns the [`ToastController`] from the nearest [`ToastProvider`].
///
/// Falls back to a component-local controller when called outside a provider.
pub fn use_toast() -> ToastController {
    if let Some(ctrl) = try_use_context::<ToastController>() {
        ctrl
    } else {
        let queue = LocalSignal::new(ToastQueue::default());
        ToastController { queue }
    }
}

/// Renders active toasts from the nearest [`ToastProvider`] with live-region semantics.
#[component]
pub fn ToastViewport(#[prop(default)] test_id: OptTextProp) -> impl View {
    let ctrl = use_toast();
    let base_id = untrack(|| test_id.get())
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_else(|| "nv-toast-viewport".to_owned());

    Show::new(
        move || !ctrl.is_empty(),
        move || {
            let base_id_stack = base_id.clone();
            let base_id_items = base_id.clone();

            let toast_list = For::new(
                move || ctrl.items(),
                |item| item.id,
                move |item_sig: ReadSignal<ToastItem>| {
                    let item = item_sig.peek();
                    let id = item.id;
                    let variant = item.variant;
                    let live = match item.live {
                        ToastLive::Polite => AriaLive::Polite,
                        ToastLive::Assertive => AriaLive::Assertive,
                    };
                    let toast_tid = format!("{base_id_items}-item-{id}");
                    let dismiss_tid = format!("{base_id_items}-dismiss-{id}");

                    let body_col = Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_col()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_width_px(0.0)
                                .gap(2.0),
                        )
                        .child(Text(item.title).style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .min_width_px(0.0)
                                .overflow_wrap(OverflowWrap::BreakWord)
                                .line_height_ratio(theme.typography.ui.line_height)
                                .text_style(TypedTextStyle {
                                    color: theme.text.primary,
                                    font_size: theme.typography.ui.size,
                                    font_weight: 600,
                                    text_align: TextAlign::Left,
                                    opacity: 1.0,
                                })
                        }))
                        .child(item.description.map(|d| {
                            Text(d).style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .min_width_px(0.0)
                                    .overflow_wrap(OverflowWrap::BreakWord)
                                    .line_height_ratio(theme.typography.caption.line_height)
                                    .text_style(TypedTextStyle {
                                        color: theme.text.secondary,
                                        font_size: theme.typography.caption.size,
                                        font_weight: 400,
                                        text_align: TextAlign::Left,
                                        opacity: 1.0,
                                    })
                            })
                        }));

                    let dismiss_btn = Node::new()
                        .test_id(dismiss_tid)
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label("Dismiss notification"),
                        )
                        .with(InteractionProps::new().focusable(true).tab_index(0i16))
                        .style(move || {
                            let theme = use_theme();
                            with_pressable_states(
                                TypedStyle::new()
                                    .flex_shrink(0.0)
                                    .min_height_px(theme.scaled_control_px(28.0))
                                    .justify_content(FlexJustify::Center)
                                    .align_items(FlexAlign::Center)
                                    .padding_xy(theme.spacing.sm, theme.spacing.xs)
                                    .surface(TypedSurfaceStyle {
                                        background: theme.surface.subtle,
                                        border_width: 1.0,
                                        border_color: theme.border.default,
                                        border_radius: theme.radius.sm,
                                        opacity: 1.0,
                                        box_shadow: None,
                                    }),
                                &theme,
                                theme.surface.subtle,
                                false,
                            )
                        })
                        .on_press(move |_| {
                            let _ = ctrl.dismiss(id);
                        })
                        .child(Text("Dismiss").style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .line_height_ratio(theme.typography.caption.line_height)
                                .text_style(TypedTextStyle {
                                    color: theme.text.primary,
                                    font_size: theme.typography.caption.size,
                                    font_weight: 600,
                                    text_align: TextAlign::Center,
                                    opacity: 1.0,
                                })
                        }));

                    Node::new()
                        .test_id(toast_tid)
                        .aria(AriaProps::new().role(AriaRole::Status).live(live))
                        .style(move || {
                            let theme = use_theme();
                            let accent = toast_tone(&theme, variant).text;
                            let stack_toast = theme.text_scale >= 1.5;
                            let card_base = if stack_toast {
                                TypedStyle::new()
                                    .flex_col()
                                    .align_items(FlexAlign::Stretch)
                            } else {
                                TypedStyle::new()
                                    .flex_row()
                                    .flex_wrap(FlexWrap::Wrap)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .align_items(FlexAlign::Center)
                            };
                            card_base
                                .min_width_px(0.0)
                                .padding(theme.spacing.md)
                                .gap(theme.spacing.sm)
                                .surface(TypedSurfaceStyle {
                                    background: theme.surface.overlay,
                                    border_width: 2.0,
                                    border_color: accent,
                                    border_radius: theme.radius.md,
                                    opacity: 1.0,
                                    box_shadow: theme.elevation.overlay,
                                })
                        })
                        .child(body_col)
                        .child(dismiss_btn)
                },
            );

            let toast_overlay =
                html_popover_mod(|| (true, OverlaySpec::manual_popover(true), Vec::new()));

            Node::new()
                .test_id(base_id_stack)
                .with(toast_overlay)
                .style(move || {
                    let theme = use_theme();
                    let is_compact = matches!(use_trait::<SizeClass>(), SizeClass::Compact);
                    let base_stack = TypedStyle::new()
                        .position_fixed()
                        .inset_bottom_px(16.0)
                        .inset_right_px(16.0)
                        .flex_col()
                        .gap(theme.spacing.sm)
                        .overflow_wrap(OverflowWrap::BreakWord)
                        .z_index(Layer::Toast.z());
                    if is_compact {
                        base_stack.inset_left_px(16.0)
                    } else {
                        base_stack.max_width_px(358.0).at(
                            MediaQuery::max_width(390),
                            RowPatch::new()
                                .inset_left(Dimension::Points(16.0))
                                .max_width(Dimension::Auto),
                        )
                    }
                })
                .child(toast_list)
        },
    )
}
