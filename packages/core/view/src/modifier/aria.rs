//! Typed WAI-ARIA ([`AriaProps`], [`merge_aria_ids`]), drag-and-drop ([`DragProps`]), and
//! scroll-container ([`ScrollProps`]) modifiers writing directly into `Accessibility`, `DragDrop`,
//! and `Scroll` word tables.

use nativeview_reactive::{create_effect_with_payload_in_scope, current_scope_id};
use nativeview_store::{NodeId, Transaction};
use nativeview_style::{OVERRIDE_OVERFLOW_ANCHOR, OVERRIDE_OVERSCROLL_X, OVERRIDE_OVERSCROLL_Y};
use nativeview_tables::tables::{
    Accessibility, AriaAutoComplete, AriaCurrent, AriaHasPopup, AriaLive, AriaOrientation,
    AriaRelations, AriaRole, AriaTriState, DragAcceptMask, DragDrop, DropEffect, OverflowAnchor,
    OverscrollBehavior, Scroll, ScrollAxes, Scrollbars,
};

use crate::context::{with_mount_cx, MountCx};
use crate::modifier::Modifier;
use crate::prop::{IntoOptProp, IntoOptTextProp, IntoProp, OptProp, OptTextProp, Prop};

/// Merges two optional space-separated ARIA IDREF lists (`aria-labelledby`, `aria-describedby`,
/// `aria-controls`) while deduplicating tokens and preserving deterministic left-to-right order.
///
/// Returns `None` when neither input contains any non-whitespace token.
pub fn merge_aria_ids(a: Option<&str>, b: Option<&str>) -> Option<String> {
    let mut out = String::new();
    for src in [a, b].into_iter().flatten() {
        for tok in src.split_ascii_whitespace() {
            let already_present = out.split_ascii_whitespace().any(|existing| existing == tok);
            if !already_present {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(tok);
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Typed, optionally reactive WAI-ARIA properties applied directly to [`Accessibility`].
#[derive(Default)]
pub struct AriaProps {
    pub role: Option<OptProp<AriaRole>>,
    pub level: Option<OptProp<u8>>,
    pub modal: Option<Prop<bool>>,
    pub live: Option<OptProp<AriaLive>>,
    pub orientation: Option<OptProp<AriaOrientation>>,
    pub autocomplete: Option<OptProp<AriaAutoComplete>>,
    pub has_popup: Option<OptProp<AriaHasPopup>>,
    pub current: Option<OptProp<AriaCurrent>>,
    pub checked: Option<OptProp<AriaTriState>>,
    pub selected: Option<OptProp<AriaTriState>>,
    pub expanded: Option<OptProp<AriaTriState>>,
    pub pressed: Option<OptProp<AriaTriState>>,
    pub hidden: Option<Prop<bool>>,
    pub invalid: Option<Prop<bool>>,
    pub multiselectable: Option<Prop<bool>>,
    pub busy: Option<Prop<bool>>,
    pub label: Option<OptTextProp>,
    pub hint: Option<OptTextProp>,
    pub value_text: Option<OptTextProp>,
    pub value_now: Option<OptProp<f32>>,
    pub value_min: Option<OptProp<f32>>,
    pub value_max: Option<OptProp<f32>>,
    pub controls: Option<OptTextProp>,
    pub labelled_by: Option<OptTextProp>,
    pub described_by: Option<OptTextProp>,
    pub active_descendant: Option<OptTextProp>,
}

impl AriaProps {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn role<M>(mut self, v: impl IntoOptProp<AriaRole, M>) -> Self {
        self.role = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn level<M>(mut self, v: impl IntoOptProp<u8, M>) -> Self {
        self.level = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn modal<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.modal = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn live<M>(mut self, v: impl IntoOptProp<AriaLive, M>) -> Self {
        self.live = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn orientation<M>(mut self, v: impl IntoOptProp<AriaOrientation, M>) -> Self {
        self.orientation = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn autocomplete<M>(mut self, v: impl IntoOptProp<AriaAutoComplete, M>) -> Self {
        self.autocomplete = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn has_popup<M>(mut self, v: impl IntoOptProp<AriaHasPopup, M>) -> Self {
        self.has_popup = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn current<M>(mut self, v: impl IntoOptProp<AriaCurrent, M>) -> Self {
        self.current = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn checked<M>(mut self, v: impl IntoOptProp<AriaTriState, M>) -> Self {
        self.checked = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn selected<M>(mut self, v: impl IntoOptProp<AriaTriState, M>) -> Self {
        self.selected = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn expanded<M>(mut self, v: impl IntoOptProp<AriaTriState, M>) -> Self {
        self.expanded = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn pressed<M>(mut self, v: impl IntoOptProp<AriaTriState, M>) -> Self {
        self.pressed = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn hidden<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.hidden = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn invalid<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.invalid = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn multiselectable<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.multiselectable = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn busy<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.busy = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn label<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.label = Some(v.into_opt_text_prop());
        self
    }

    #[inline]
    pub fn hint<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.hint = Some(v.into_opt_text_prop());
        self
    }

    #[inline]
    pub fn value_text<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.value_text = Some(v.into_opt_text_prop());
        self
    }

    #[inline]
    pub fn value_now<M>(mut self, v: impl IntoOptProp<f32, M>) -> Self {
        self.value_now = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn value_min<M>(mut self, v: impl IntoOptProp<f32, M>) -> Self {
        self.value_min = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn value_max<M>(mut self, v: impl IntoOptProp<f32, M>) -> Self {
        self.value_max = Some(v.into_opt_prop());
        self
    }

    #[inline]
    pub fn controls<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.controls = Some(v.into_opt_text_prop());
        self
    }

    #[inline]
    pub fn labelled_by<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.labelled_by = Some(v.into_opt_text_prop());
        self
    }

    #[inline]
    pub fn described_by<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.described_by = Some(v.into_opt_text_prop());
        self
    }

    #[inline]
    pub fn active_descendant<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.active_descendant = Some(v.into_opt_text_prop());
        self
    }
}

fn bind_opt_prop<T: Copy + 'static>(
    cx: &mut MountCx<'_>,
    node: NodeId,
    prop: Option<OptProp<T>>,
    mut write: impl FnMut(&mut Transaction<'_>, NodeId, Option<T>) + 'static,
) {
    let Some(prop) = prop else {
        return;
    };
    match prop {
        OptProp::Static(v) => write(&mut cx.tx, node, v),
        reactive => {
            let scope = current_scope_id();
            create_effect_with_payload_in_scope(scope, move |payload| {
                let v = reactive.with(|o| o.copied());
                let _ = with_mount_cx(payload, |cx| {
                    if cx.tx.store().is_live(node) {
                        write(&mut cx.tx, node, v);
                    }
                });
            });
        }
    }
}

fn bind_prop<T: Copy + 'static>(
    cx: &mut MountCx<'_>,
    node: NodeId,
    prop: Option<Prop<T>>,
    mut write: impl FnMut(&mut Transaction<'_>, NodeId, T) + 'static,
) {
    let Some(prop) = prop else {
        return;
    };
    match prop {
        Prop::Static(v) => write(&mut cx.tx, node, v),
        reactive => {
            let scope = current_scope_id();
            create_effect_with_payload_in_scope(scope, move |payload| {
                let v = reactive.with(|val| *val);
                let _ = with_mount_cx(payload, |cx| {
                    if cx.tx.store().is_live(node) {
                        write(&mut cx.tx, node, v);
                    }
                });
            });
        }
    }
}

fn bind_opt_text(
    cx: &mut MountCx<'_>,
    node: NodeId,
    prop: Option<OptTextProp>,
    mut write: impl FnMut(&mut Transaction<'_>, NodeId, Option<&str>) + 'static,
) {
    let Some(prop) = prop else {
        return;
    };
    match prop {
        OptTextProp::Static(opt) => write(&mut cx.tx, node, opt.as_deref()),
        reactive => {
            let scope = current_scope_id();
            create_effect_with_payload_in_scope(scope, move |payload| {
                reactive.with_str(|s| {
                    let _ = with_mount_cx(payload, |cx| {
                        if cx.tx.store().is_live(node) {
                            write(&mut cx.tx, node, s);
                        }
                    });
                });
            });
        }
    }
}

#[derive(Clone, Copy)]
enum RelationField {
    Controls,
    LabelledBy,
    DescribedBy,
    ActiveDescendant,
}

fn set_aria_relation(tx: &mut Transaction<'_>, node: NodeId, field: RelationField, value: Option<&str>) {
    let v = value.unwrap_or("");
    if v.is_empty() && !tx.store().has::<Accessibility>(node) {
        return;
    }
    let mut rel = tx
        .store()
        .try_row::<Accessibility>(node)
        .and_then(|a| {
            let r = a.relations();
            (!r.is_none())
                .then(|| tx.store().resource::<AriaRelations>(r).map(|v| v.to_owned()))
                .flatten()
        })
        .unwrap_or_default();
    match field {
        RelationField::Controls => rel.controls = v.to_owned(),
        RelationField::LabelledBy => rel.labelled_by = v.to_owned(),
        RelationField::DescribedBy => rel.described_by = v.to_owned(),
        RelationField::ActiveDescendant => rel.active_descendant = v.to_owned(),
    }
    let next = (!rel.controls.is_empty()
        || !rel.labelled_by.is_empty()
        || !rel.described_by.is_empty()
        || !rel.active_descendant.is_empty())
    .then_some(rel);
    tx.edit::<Accessibility>(node).relations(next.as_ref());
}

impl Modifier for AriaProps {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        bind_opt_prop(cx, node, self.role, |tx, n, v| {
            tx.edit::<Accessibility>(n).role(v);
        });
        bind_opt_prop(cx, node, self.level, |tx, n, v| {
            let lvl = v.filter(|&x| x > 0);
            tx.edit::<Accessibility>(n).level(lvl);
        });
        bind_prop(cx, node, self.modal, |tx, n, v| {
            tx.edit::<Accessibility>(n).modal(v);
        });
        bind_opt_prop(cx, node, self.live, |tx, n, v| {
            tx.edit::<Accessibility>(n).live(v);
        });
        bind_opt_prop(cx, node, self.orientation, |tx, n, v| {
            tx.edit::<Accessibility>(n).orientation(v);
        });
        bind_opt_prop(cx, node, self.autocomplete, |tx, n, v| {
            tx.edit::<Accessibility>(n).autocomplete(v);
        });
        bind_opt_prop(cx, node, self.has_popup, |tx, n, v| {
            tx.edit::<Accessibility>(n).has_popup(v);
        });
        bind_opt_prop(cx, node, self.current, |tx, n, v| {
            tx.edit::<Accessibility>(n).current(v);
        });
        bind_opt_prop(cx, node, self.checked, |tx, n, v| {
            tx.edit::<Accessibility>(n).checked(v);
        });
        bind_opt_prop(cx, node, self.selected, |tx, n, v| {
            tx.edit::<Accessibility>(n).selected(v);
        });
        bind_opt_prop(cx, node, self.expanded, |tx, n, v| {
            tx.edit::<Accessibility>(n).expanded(v);
        });
        bind_opt_prop(cx, node, self.pressed, |tx, n, v| {
            tx.edit::<Accessibility>(n).pressed(v);
        });
        bind_prop(cx, node, self.hidden, |tx, n, v| {
            tx.edit::<Accessibility>(n).hidden(v);
        });
        bind_prop(cx, node, self.invalid, |tx, n, v| {
            tx.edit::<Accessibility>(n).invalid(v);
        });
        bind_prop(cx, node, self.multiselectable, |tx, n, v| {
            tx.edit::<Accessibility>(n).multiselectable(v);
        });
        bind_prop(cx, node, self.busy, |tx, n, v| {
            tx.edit::<Accessibility>(n).busy(v);
        });
        bind_opt_text(cx, node, self.label, |tx, n, v| {
            if v.is_some() || tx.store().has::<Accessibility>(n) {
                tx.edit::<Accessibility>(n).label(v.unwrap_or(""));
            }
        });
        bind_opt_text(cx, node, self.hint, |tx, n, v| {
            if v.is_some() || tx.store().has::<Accessibility>(n) {
                tx.edit::<Accessibility>(n).hint(v.unwrap_or(""));
            }
        });
        bind_opt_text(cx, node, self.value_text, |tx, n, v| {
            if v.is_some() || tx.store().has::<Accessibility>(n) {
                tx.edit::<Accessibility>(n).value_text(v.unwrap_or(""));
            }
        });
        bind_opt_prop(cx, node, self.value_now, |tx, n, v| {
            tx.edit::<Accessibility>(n).value_now(v);
        });
        bind_opt_prop(cx, node, self.value_min, |tx, n, v| {
            tx.edit::<Accessibility>(n).value_min(v);
        });
        bind_opt_prop(cx, node, self.value_max, |tx, n, v| {
            tx.edit::<Accessibility>(n).value_max(v);
        });
        bind_opt_text(cx, node, self.controls, |tx, n, v| {
            set_aria_relation(tx, n, RelationField::Controls, v);
        });
        bind_opt_text(cx, node, self.labelled_by, |tx, n, v| {
            set_aria_relation(tx, n, RelationField::LabelledBy, v);
        });
        bind_opt_text(cx, node, self.described_by, |tx, n, v| {
            set_aria_relation(tx, n, RelationField::DescribedBy, v);
        });
        bind_opt_text(cx, node, self.active_descendant, |tx, n, v| {
            set_aria_relation(tx, n, RelationField::ActiveDescendant, v);
        });
    }
}

/// Typed drag-and-drop configuration modifier writing directly to [`DragDrop`].
#[derive(Default)]
pub struct DragProps {
    pub draggable: Option<Prop<bool>>,
    pub accept: Option<Prop<DragAcceptMask>>,
    pub drop_effect: Option<Prop<DropEffect>>,
    pub drag_mime: Option<OptTextProp>,
    pub drag_data: Option<OptTextProp>,
}

impl DragProps {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn draggable<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.draggable = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn accept<M>(mut self, v: impl IntoProp<DragAcceptMask, M>) -> Self {
        self.accept = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn drop_effect<M>(mut self, v: impl IntoProp<DropEffect, M>) -> Self {
        self.drop_effect = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn drag_mime<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.drag_mime = Some(v.into_opt_text_prop());
        self
    }

    #[inline]
    pub fn drag_data<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.drag_data = Some(v.into_opt_text_prop());
        self
    }
}

impl Modifier for DragProps {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        bind_prop(cx, node, self.draggable, |tx, n, v| {
            tx.edit::<DragDrop>(n).draggable(v);
        });
        bind_prop(cx, node, self.accept, |tx, n, v| {
            tx.edit::<DragDrop>(n).accept(v);
        });
        bind_prop(cx, node, self.drop_effect, |tx, n, v| {
            tx.edit::<DragDrop>(n).drop_effect(v);
        });
        bind_opt_text(cx, node, self.drag_mime, |tx, n, v| {
            if v.is_some() || tx.store().has::<DragDrop>(n) {
                tx.edit::<DragDrop>(n).drag_mime(v.unwrap_or(""));
            }
        });
        bind_opt_text(cx, node, self.drag_data, |tx, n, v| {
            if v.is_some() || tx.store().has::<DragDrop>(n) {
                tx.edit::<DragDrop>(n).drag_data(v.unwrap_or(""));
            }
        });
    }
}

/// Typed scroll-container configuration modifier writing directly to [`Scroll`].
#[derive(Default)]
pub struct ScrollProps {
    pub axes: Option<Prop<ScrollAxes>>,
    pub scrollbars: Option<Prop<Scrollbars>>,
    pub overscroll_behavior_x: Option<Prop<OverscrollBehavior>>,
    pub overscroll_behavior_y: Option<Prop<OverscrollBehavior>>,
    pub overflow_anchor: Option<Prop<OverflowAnchor>>,
    pub paging: Option<Prop<bool>>,
    pub bounce: Option<Prop<bool>>,
}

impl ScrollProps {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn axes<M>(mut self, v: impl IntoProp<ScrollAxes, M>) -> Self {
        self.axes = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn scrollbars<M>(mut self, v: impl IntoProp<Scrollbars, M>) -> Self {
        self.scrollbars = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn overscroll_behavior_x<M>(mut self, v: impl IntoProp<OverscrollBehavior, M>) -> Self {
        self.overscroll_behavior_x = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn overscroll_behavior_y<M>(mut self, v: impl IntoProp<OverscrollBehavior, M>) -> Self {
        self.overscroll_behavior_y = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn overflow_anchor<M>(mut self, v: impl IntoProp<OverflowAnchor, M>) -> Self {
        self.overflow_anchor = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn paging<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.paging = Some(v.into_prop());
        self
    }

    #[inline]
    pub fn bounce<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.bounce = Some(v.into_prop());
        self
    }
}

impl Modifier for ScrollProps {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let mut extra = 0u32;
        if self.overscroll_behavior_x.is_some() {
            extra |= OVERRIDE_OVERSCROLL_X;
        }
        if self.overscroll_behavior_y.is_some() {
            extra |= OVERRIDE_OVERSCROLL_Y;
        }
        if self.overflow_anchor.is_some() {
            extra |= OVERRIDE_OVERFLOW_ANCHOR;
        }
        if extra != 0 {
            cx.mark_style_override(node, |m| {
                m.extra |= extra;
            });
        }
        // A `ScrollProps` modifier declares a scroll container: materialise the `Scroll` row even
        // when every field keeps its default.
        cx.tx.edit::<Scroll>(node);
        bind_prop(cx, node, self.axes, |tx, n, v| {
            tx.edit::<Scroll>(n).axes(v);
        });
        bind_prop(cx, node, self.scrollbars, |tx, n, v| {
            tx.edit::<Scroll>(n).scrollbars(v);
        });
        bind_prop(cx, node, self.overscroll_behavior_x, |tx, n, v| {
            tx.edit::<Scroll>(n).overscroll_behavior_x(v);
        });
        bind_prop(cx, node, self.overscroll_behavior_y, |tx, n, v| {
            tx.edit::<Scroll>(n).overscroll_behavior_y(v);
        });
        bind_prop(cx, node, self.overflow_anchor, |tx, n, v| {
            tx.edit::<Scroll>(n).overflow_anchor(v);
        });
        bind_prop(cx, node, self.paging, |tx, n, v| {
            tx.edit::<Scroll>(n).paging(v);
        });
        bind_prop(cx, node, self.bounce, |tx, n, v| {
            tx.edit::<Scroll>(n).bounce(v);
        });
    }
}
