//! Typed WAI-ARIA ([`AriaProps`], [`merge_aria_ids`]) modifiers writing directly into the
//! `Accessibility` and `AriaRelations` word tables.

use nativeview_reactive::{create_effect_with_payload_in_scope, current_scope_id};
use nativeview_store::{NodeId, Transaction};
use nativeview_tables::tables::{
    Accessibility, AriaAutoComplete, AriaCurrent, AriaHasPopup, AriaLive, AriaOrientation,
    AriaRelations, AriaRole, AriaTriState,
};

use crate::context::{MountCx, with_mount_cx};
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
    if out.is_empty() { None } else { Some(out) }
}

/// Typed, optionally reactive WAI-ARIA properties applied directly to [`Accessibility`].
#[derive(Default)]
pub struct AriaProps {
    /// Semantic WAI-ARIA role (`button`, `dialog`, `tab`, etc.).
    pub role: Option<OptProp<AriaRole>>,
    /// Heading or tree-item hierarchical level (`aria-level`).
    pub level: Option<OptProp<u8>>,
    /// Whether a list is ordered (`<ol>` instead of `<ul>`).
    pub ordered: Option<Prop<bool>>,
    /// Whether an ordered list counts down (`<ol reversed>`).
    pub reversed: Option<Prop<bool>>,
    /// Counter value of a list's first item (`<ol start>`).
    pub list_start: Option<OptProp<i32>>,
    /// Whether an overlay/dialog is modal (`aria-modal`).
    pub modal: Option<Prop<bool>>,
    /// Live-region politeness setting (`aria-live`).
    pub live: Option<OptProp<AriaLive>>,
    /// Widget orientation (`aria-orientation`).
    pub orientation: Option<OptProp<AriaOrientation>>,
    /// Autocomplete behavior (`aria-autocomplete`).
    pub autocomplete: Option<OptProp<AriaAutoComplete>>,
    /// Popup menu/dialog kind triggered by this control (`aria-haspopup`).
    pub has_popup: Option<OptProp<AriaHasPopup>>,
    /// Current item indicator in a navigation or step set (`aria-current`).
    pub current: Option<OptProp<AriaCurrent>>,
    /// Checked tri-state (`aria-checked`).
    pub checked: Option<OptProp<AriaTriState>>,
    /// Selected tri-state (`aria-selected`).
    pub selected: Option<OptProp<AriaTriState>>,
    /// Expanded/collapsed tri-state (`aria-expanded`).
    pub expanded: Option<OptProp<AriaTriState>>,
    /// Toggle-button pressed tri-state (`aria-pressed`).
    pub pressed: Option<OptProp<AriaTriState>>,
    /// Whether the element is hidden from assistive technologies (`aria-hidden`).
    pub hidden: Option<Prop<bool>>,
    /// Whether the input value failed validation (`aria-invalid`).
    pub invalid: Option<Prop<bool>>,
    /// Whether multiple items can be selected (`aria-multiselectable`).
    pub multiselectable: Option<Prop<bool>>,
    /// Whether the region is currently updating (`aria-busy`).
    pub busy: Option<Prop<bool>>,
    /// Whether a textbox accepts multi-line input (`aria-multiline`).
    pub multiline: Option<Prop<bool>>,
    /// Whether an editable widget is read-only (`aria-readonly`).
    pub read_only: Option<Prop<bool>>,
    /// Whether user input is required before form submission (`aria-required`).
    pub required: Option<Prop<bool>>,
    /// HTML `hidden="until-found"` collapsed-but-searchable visibility state.
    pub until_found: Option<Prop<bool>>,
    /// Accessible name string (`aria-label`).
    pub label: Option<OptTextProp>,
    /// Accessible description or usage hint.
    pub hint: Option<OptTextProp>,
    /// Human-readable text alternative for a range value (`aria-valuetext`).
    pub value_text: Option<OptTextProp>,
    /// Keyboard shortcuts activating or focusing this element (`aria-keyshortcuts`).
    pub key_shortcuts: Option<OptTextProp>,
    /// Current numeric value for range widgets (`aria-valuenow`).
    pub value_now: Option<OptProp<f32>>,
    /// Minimum numeric value for range widgets (`aria-valuemin`).
    pub value_min: Option<OptProp<f32>>,
    /// Maximum numeric value for range widgets (`aria-valuemax`).
    pub value_max: Option<OptProp<f32>>,
    /// Space-separated IDREF list of controlled elements (`aria-controls`).
    pub controls: Option<OptTextProp>,
    /// Space-separated IDREF list of labelling elements (`aria-labelledby`).
    pub labelled_by: Option<OptTextProp>,
    /// Space-separated IDREF list of describing elements (`aria-describedby`).
    pub described_by: Option<OptTextProp>,
    /// IDREF of the currently active descendant inside a composite widget (`aria-activedescendant`).
    pub active_descendant: Option<OptTextProp>,
    /// Space-separated IDREF list of elements that belong into this one, wherever they are (`aria-owns`).
    pub owns: Option<OptTextProp>,
}

impl AriaProps {
    /// Creates an empty [`AriaProps`] builder.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the semantic [`AriaRole`].
    #[inline]
    pub fn role<M>(mut self, v: impl IntoOptProp<AriaRole, M>) -> Self {
        self.role = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-level`.
    #[inline]
    pub fn level<M>(mut self, v: impl IntoOptProp<u8, M>) -> Self {
        self.level = Some(v.into_opt_prop());
        self
    }

    /// Marks a list as ordered (`<ol>`).
    #[inline]
    pub fn ordered<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.ordered = Some(v.into_prop());
        self
    }

    /// Makes a list count down (`<ol reversed>`).
    #[inline]
    pub fn reversed<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.reversed = Some(v.into_prop());
        self
    }

    /// Sets the counter value of a list's first item (`<ol start>`; `None` = `1`, or the item
    /// count when reversed).
    #[inline]
    pub fn list_start<M>(mut self, v: impl IntoOptProp<i32, M>) -> Self {
        self.list_start = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-modal`.
    #[inline]
    pub fn modal<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.modal = Some(v.into_prop());
        self
    }

    /// Sets `aria-live`.
    #[inline]
    pub fn live<M>(mut self, v: impl IntoOptProp<AriaLive, M>) -> Self {
        self.live = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-orientation`.
    #[inline]
    pub fn orientation<M>(mut self, v: impl IntoOptProp<AriaOrientation, M>) -> Self {
        self.orientation = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-autocomplete`.
    #[inline]
    pub fn autocomplete<M>(mut self, v: impl IntoOptProp<AriaAutoComplete, M>) -> Self {
        self.autocomplete = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-haspopup`.
    #[inline]
    pub fn has_popup<M>(mut self, v: impl IntoOptProp<AriaHasPopup, M>) -> Self {
        self.has_popup = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-current`.
    #[inline]
    pub fn current<M>(mut self, v: impl IntoOptProp<AriaCurrent, M>) -> Self {
        self.current = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-checked`.
    #[inline]
    pub fn checked<M>(mut self, v: impl IntoOptProp<AriaTriState, M>) -> Self {
        self.checked = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-selected`.
    #[inline]
    pub fn selected<M>(mut self, v: impl IntoOptProp<AriaTriState, M>) -> Self {
        self.selected = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-expanded`.
    #[inline]
    pub fn expanded<M>(mut self, v: impl IntoOptProp<AriaTriState, M>) -> Self {
        self.expanded = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-pressed`.
    #[inline]
    pub fn pressed<M>(mut self, v: impl IntoOptProp<AriaTriState, M>) -> Self {
        self.pressed = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-hidden`.
    #[inline]
    pub fn hidden<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.hidden = Some(v.into_prop());
        self
    }

    /// Sets `aria-invalid`.
    #[inline]
    pub fn invalid<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.invalid = Some(v.into_prop());
        self
    }

    /// Sets `aria-multiselectable`.
    #[inline]
    pub fn multiselectable<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.multiselectable = Some(v.into_prop());
        self
    }

    /// Sets `aria-busy`.
    #[inline]
    pub fn busy<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.busy = Some(v.into_prop());
        self
    }

    /// Sets `aria-multiline`.
    #[inline]
    pub fn multiline<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.multiline = Some(v.into_prop());
        self
    }

    /// Sets `aria-readonly`.
    #[inline]
    pub fn read_only<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.read_only = Some(v.into_prop());
        self
    }

    /// Sets `aria-required`.
    #[inline]
    pub fn required<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.required = Some(v.into_prop());
        self
    }

    /// Sets HTML `hidden="until-found"` collapsed-but-searchable visibility state.
    #[inline]
    pub fn until_found<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.until_found = Some(v.into_prop());
        self
    }

    /// Sets `aria-label`.
    #[inline]
    pub fn label<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.label = Some(v.into_opt_text_prop());
        self
    }

    /// Sets the accessible description / hint string.
    #[inline]
    pub fn hint<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.hint = Some(v.into_opt_text_prop());
        self
    }

    /// Sets `aria-valuetext`.
    #[inline]
    pub fn value_text<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.value_text = Some(v.into_opt_text_prop());
        self
    }

    /// Sets `aria-keyshortcuts`.
    #[inline]
    pub fn key_shortcuts<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.key_shortcuts = Some(v.into_opt_text_prop());
        self
    }

    /// Sets `aria-valuenow`.
    #[inline]
    pub fn value_now<M>(mut self, v: impl IntoOptProp<f32, M>) -> Self {
        self.value_now = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-valuemin`.
    #[inline]
    pub fn value_min<M>(mut self, v: impl IntoOptProp<f32, M>) -> Self {
        self.value_min = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-valuemax`.
    #[inline]
    pub fn value_max<M>(mut self, v: impl IntoOptProp<f32, M>) -> Self {
        self.value_max = Some(v.into_opt_prop());
        self
    }

    /// Sets `aria-controls` IDREF list.
    #[inline]
    pub fn controls<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.controls = Some(v.into_opt_text_prop());
        self
    }

    /// Sets `aria-labelledby` IDREF list.
    #[inline]
    pub fn labelled_by<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.labelled_by = Some(v.into_opt_text_prop());
        self
    }

    /// Sets `aria-describedby` IDREF list.
    #[inline]
    pub fn described_by<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.described_by = Some(v.into_opt_text_prop());
        self
    }

    /// Sets `aria-activedescendant` IDREF.
    #[inline]
    pub fn active_descendant<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.active_descendant = Some(v.into_opt_text_prop());
        self
    }

    /// Sets `aria-owns` IDREF list: elements that belong into this one, although they are somewhere else in the tree.
    #[inline]
    pub fn owns<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.owns = Some(v.into_opt_text_prop());
        self
    }
}

pub(super) fn bind_opt_prop<T: Copy + 'static>(
    cx: &mut MountCx<'_>,
    node: NodeId,
    prop: Option<OptProp<T>>,
    write: fn(&mut Transaction<'_>, NodeId, Option<T>),
) {
    let Some(prop) = prop else {
        return;
    };
    match prop {
        OptProp::Static(v) => write(&mut cx.tx, node, v),
        reactive => {
            let scope = current_scope_id();
            create_effect_with_payload_in_scope(scope, move |payload| {
                let v = reactive.get_reactive();
                let _ = with_mount_cx(payload, |cx| {
                    if cx.tx.store().is_live(node) {
                        write(&mut cx.tx, node, v);
                    }
                });
            });
        }
    }
}

pub(super) fn bind_prop<T: Copy + 'static>(
    cx: &mut MountCx<'_>,
    node: NodeId,
    prop: Option<Prop<T>>,
    write: fn(&mut Transaction<'_>, NodeId, T),
) {
    let Some(prop) = prop else {
        return;
    };
    match prop {
        Prop::Static(v) => write(&mut cx.tx, node, v),
        reactive => {
            let scope = current_scope_id();
            create_effect_with_payload_in_scope(scope, move |payload| {
                let v = reactive.get_reactive();
                let _ = with_mount_cx(payload, |cx| {
                    if cx.tx.store().is_live(node) {
                        write(&mut cx.tx, node, v);
                    }
                });
            });
        }
    }
}

pub(super) fn bind_opt_text(
    cx: &mut MountCx<'_>,
    node: NodeId,
    prop: Option<OptTextProp>,
    write: fn(&mut Transaction<'_>, NodeId, Option<&str>),
) {
    let Some(prop) = prop else {
        return;
    };
    match prop {
        OptTextProp::Static(opt) => write(&mut cx.tx, node, opt.as_deref()),
        reactive => {
            let scope = current_scope_id();
            create_effect_with_payload_in_scope(scope, move |payload| {
                reactive.with_str_reactive_dyn(&mut |s| {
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
    Owns,
}

fn set_aria_relation(
    tx: &mut Transaction<'_>,
    node: NodeId,
    field: RelationField,
    value: Option<&str>,
) {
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
                .then(|| {
                    tx.store()
                        .resource::<AriaRelations>(r)
                        .map(|v| v.to_owned())
                })
                .flatten()
        })
        .unwrap_or_default();
    match field {
        RelationField::Controls => rel.controls = v.to_owned(),
        RelationField::LabelledBy => rel.labelled_by = v.to_owned(),
        RelationField::DescribedBy => rel.described_by = v.to_owned(),
        RelationField::ActiveDescendant => rel.active_descendant = v.to_owned(),
        RelationField::Owns => rel.owns = v.to_owned(),
    }
    let next = (!rel.controls.is_empty()
        || !rel.labelled_by.is_empty()
        || !rel.described_by.is_empty()
        || !rel.active_descendant.is_empty()
        || !rel.owns.is_empty())
    .then_some(rel);
    tx.edit::<Accessibility>(node).relations(next.as_ref());
}

fn set_aria_controls(tx: &mut Transaction<'_>, node: NodeId, value: Option<&str>) {
    set_aria_relation(tx, node, RelationField::Controls, value);
}

fn set_aria_labelled_by(tx: &mut Transaction<'_>, node: NodeId, value: Option<&str>) {
    set_aria_relation(tx, node, RelationField::LabelledBy, value);
}

fn set_aria_described_by(tx: &mut Transaction<'_>, node: NodeId, value: Option<&str>) {
    set_aria_relation(tx, node, RelationField::DescribedBy, value);
}

fn set_aria_active_descendant(tx: &mut Transaction<'_>, node: NodeId, value: Option<&str>) {
    set_aria_relation(tx, node, RelationField::ActiveDescendant, value);
}

fn set_aria_owns(tx: &mut Transaction<'_>, node: NodeId, value: Option<&str>) {
    set_aria_relation(tx, node, RelationField::Owns, value);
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
        bind_prop(cx, node, self.ordered, |tx, n, v| {
            tx.edit::<Accessibility>(n).ordered(v);
        });
        bind_prop(cx, node, self.reversed, |tx, n, v| {
            tx.edit::<Accessibility>(n).reversed(v);
        });
        bind_opt_prop(cx, node, self.list_start, |tx, n, v| {
            tx.edit::<Accessibility>(n).list_start(v);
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
        bind_prop(cx, node, self.multiline, |tx, n, v| {
            tx.edit::<Accessibility>(n).multiline(v);
        });
        bind_prop(cx, node, self.read_only, |tx, n, v| {
            tx.edit::<Accessibility>(n).read_only(v);
        });
        bind_prop(cx, node, self.required, |tx, n, v| {
            tx.edit::<Accessibility>(n).required(v);
        });
        bind_prop(cx, node, self.until_found, |tx, n, v| {
            tx.edit::<Accessibility>(n).until_found(v);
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
        bind_opt_text(cx, node, self.key_shortcuts, |tx, n, v| {
            if v.is_some() || tx.store().has::<Accessibility>(n) {
                tx.edit::<Accessibility>(n).key_shortcuts(v.unwrap_or(""));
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
        bind_opt_text(cx, node, self.controls, set_aria_controls);
        bind_opt_text(cx, node, self.labelled_by, set_aria_labelled_by);
        bind_opt_text(cx, node, self.described_by, set_aria_described_by);
        bind_opt_text(cx, node, self.active_descendant, set_aria_active_descendant);
        bind_opt_text(cx, node, self.owns, set_aria_owns);
    }
}
