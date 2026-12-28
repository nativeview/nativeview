//! [`FieldText`]: the visible label, helper and error text every form control composes around
//! itself, whether it draws its own chrome or mounts an OS-native leaf.
//!
//! One accessible name: the control carries it itself (`aria-label`, which every host reads) and
//! points `aria-labelledby` at the visible label. The visible label is hidden from assistive
//! technology, so a screen reader announces the name once, on the control, while the label stays
//! associated with it (AccName and the AccessKit tree resolve hidden `aria-labelledby` targets).
//! Helper and error text stay in the tree and are referenced by `aria-describedby`; the error is
//! an assertive alert and replaces the helper while shown.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_reactive::{CopyProp, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_view::{AriaProps, Node, OptTextProp, Show, Text, TextView, View};

use crate::components::interactive::use_instance_id;
use crate::components::tooltip::{TooltipTriggerContext, merge_aria_describedby};
use crate::theme::use_theme;

/// Reactive optional text of a control prop (`OptTextProp::into_copy`).
pub type OptText = CopyProp<Option<Cow<'static, str>>>;

/// Base element id of a control: its non-empty `id`, else its `test_id`, else a unique
/// `{prefix}-<n>` id.
pub fn field_base_id(prefix: &str, id: OptText, test_id: OptText) -> String {
    let (id, test_id) = untrack(|| (id.get(), test_id.get()));
    use_instance_id(
        prefix,
        id.as_deref()
            .filter(|s| !s.is_empty())
            .or(test_id.as_deref()),
    )
}

/// The root node a field lays its label, control and messages out in (`data-slot` `slot`), styled
/// by the control's `root` recipe slot (`class`) and its `nv_style` prop.
pub fn field_root(
    slot: &'static str,
    class: impl Fn() -> StyleSpec + 'static,
    nv_style: CopyProp<Option<TypedStyle>>,
) -> Node {
    Node::new()
        .data_slot(slot)
        .class(class)
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
}

/// Ids and reactive text of one control's visible label, helper and error.
#[derive(Clone)]
pub struct FieldText {
    label: OptText,
    accessibility_label: OptText,
    helper: Option<OptText>,
    error: Option<OptText>,
    base_id: Rc<str>,
    label_id: Rc<str>,
    helper_id: Rc<str>,
    error_id: Rc<str>,
    reserve_caption_height: bool,
}

impl FieldText {
    /// Text of the control whose element ids derive from `base_id` (`{base_id}-label`, `-helper`,
    /// `-error`). `accessibility_label`, when non-empty, overrides the visible label as the name.
    pub fn new(base_id: &str, label: OptText, accessibility_label: OptText) -> Self {
        Self {
            label,
            accessibility_label,
            helper: None,
            error: None,
            base_id: base_id.into(),
            label_id: format!("{base_id}-label").into(),
            helper_id: format!("{base_id}-helper").into(),
            error_id: format!("{base_id}-error").into(),
            reserve_caption_height: false,
        }
    }

    /// Adds helper and error text below the control, reserving single-line caption height ONLY
    /// when a helper or error slot is actually configured (so bare inputs with neither pay zero
    /// extra vertical space, while helper/error swaps cause zero vertical layout jump).
    pub fn with_messages(mut self, helper: OptText, error: OptText) -> Self {
        let configured = helper.is_reactive()
            || error.is_reactive()
            || untrack(|| helper.get().is_some() || error.get().is_some());
        self.helper = Some(helper);
        self.error = Some(error);
        self.reserve_caption_height = configured;
        self
    }

    /// Explicitly overrides whether [`Self::message_view`] reserves single-line caption height.
    #[inline]
    pub const fn reserve_caption_space(mut self, reserve: bool) -> Self {
        self.reserve_caption_height = reserve;
        self
    }

    /// The control's base element id (see [`field_base_id`]).
    pub fn base_id(&self) -> &str {
        &self.base_id
    }

    /// Id of the visible label element (an `aria-labelledby` target).
    #[cfg_attr(not(feature = "overlays"), allow(dead_code))]
    pub fn label_id(&self) -> &str {
        &self.label_id
    }

    /// The control's accessible name: the explicit accessibility label when non-empty, otherwise
    /// the visible label.
    pub fn name(&self) -> OptTextProp {
        let (label, a11y) = (self.label, self.accessibility_label);
        OptTextProp::Derived(Box::new(move || {
            a11y.get().filter(|s| !s.is_empty()).or_else(|| label.get())
        }))
    }

    /// `aria-labelledby` of the control: the visible label while one is shown and no explicit
    /// accessibility label replaces it.
    pub fn labelled_by(&self) -> OptTextProp {
        let (label, a11y, id) = (self.label, self.accessibility_label, self.label_id.clone());
        OptTextProp::Derived(Box::new(move || {
            if a11y.get().is_some_and(|s| !s.is_empty()) {
                return None;
            }
            label.get().map(|_| Cow::Owned(id.to_string()))
        }))
    }

    /// `aria-describedby` of the control: `own` ids, then the error while shown (else the
    /// helper), then the active tooltip bubble of an enclosing `Tooltip` (`tip`).
    pub fn described_by(
        &self,
        own: Option<OptText>,
        tip: Option<TooltipTriggerContext>,
    ) -> OptTextProp {
        let (helper, error) = (self.helper, self.error);
        let (helper_id, error_id) = (self.helper_id.clone(), self.error_id.clone());
        OptTextProp::Derived(Box::new(move || {
            let message = if error.is_some_and(|e| e.get().is_some()) {
                Some(&error_id)
            } else if helper.is_some_and(|h| h.get().is_some()) {
                Some(&helper_id)
            } else {
                None
            };
            let own = own.and_then(|o| o.get());
            let ids = nativeview_view::merge_aria_ids(own.as_deref(), message.map(|id| &**id));
            merge_aria_describedby(ids, tip).map(Cow::Owned)
        }))
    }

    /// The `aria-labelledby` modifier for a control whose own props set its name (an OS-native
    /// leaf, a `Pressable`).
    #[cfg_attr(
        not(any(
            feature = "checkbox",
            feature = "toggle",
            feature = "slider",
            feature = "select",
            feature = "date-picker"
        )),
        allow(dead_code)
    )]
    pub fn labelled_by_aria(&self) -> AriaProps {
        AriaProps::new().labelled_by(self.labelled_by())
    }

    /// The visible label (`data-slot` `slot`, styled by `class`) while the label is set. `press`
    /// makes it activate the control, like an HTML `<label>`.
    pub fn label_view<C>(
        &self,
        slot: &'static str,
        class: C,
        press: Option<Rc<dyn Fn()>>,
    ) -> impl View + use<C>
    where
        C: Fn() -> StyleSpec + Clone + 'static,
    {
        let (label, id) = (self.label, self.label_id.clone());
        Show::new(
            move || label.get().is_some(),
            move || {
                let text =
                    field_text(label, &id, slot, class.clone()).aria(AriaProps::new().hidden(true));
                match press.clone() {
                    Some(press) => text.on_press(move |_| press()),
                    None => text,
                }
            },
        )
    }

    /// The error (a polite status region) while set, otherwise the helper while set. When
    /// `reserve_caption_height` is `true`, keeps a stable caption slot reserving line-height so
    /// error/helper swaps never cause vertical layout shift; when `false` (bare unconfigured
    /// controls), mounts no caption node until a message is present so bare inputs pay zero gap or
    /// vertical space.
    pub fn message_view<E, H>(
        &self,
        slots: [&'static str; 2],
        error_class: E,
        helper_class: H,
    ) -> impl View + use<E, H>
    where
        E: Fn() -> StyleSpec + Clone + 'static,
        H: Fn() -> StyleSpec + Clone + 'static,
    {
        let error = self.error.unwrap_or_else(|| OptText::from_static(None));
        let helper = self.helper.unwrap_or_else(|| OptText::from_static(None));
        let (error_id, helper_id) = (self.error_id.clone(), self.helper_id.clone());
        let [error_slot, helper_slot] = slots;
        let reserve = self.reserve_caption_height;
        Show::new(
            move || reserve || error.get().is_some() || helper.get().is_some(),
            move || {
                let error_class = error_class.clone();
                let helper_class = helper_class.clone();
                let error_id = error_id.clone();
                let helper_id = helper_id.clone();
                let inner = Show::new(
                    move || error.get().is_some(),
                    move || {
                        field_text(error, &error_id, error_slot, error_class.clone()).aria(
                            AriaProps::new()
                                .role(AriaRole::Status)
                                .live(AriaLive::Polite),
                        )
                    },
                )
                .fallback(move || {
                    let (helper_id, helper_class) = (helper_id.clone(), helper_class.clone());
                    Show::new(
                        move || helper.get().is_some(),
                        move || field_text(helper, &helper_id, helper_slot, helper_class.clone()),
                    )
                });
                Node::new()
                    .data_slot("field-caption-slot")
                    .style(move || {
                        let mut st = TypedStyle::col().min_width_px(0.0);
                        if reserve {
                            let theme = use_theme();
                            let caption_h = (theme.typography.label.size
                                * theme.typography.label.line_height)
                                .ceil();
                            st = st.min_height_px(caption_h);
                        }
                        st
                    })
                    .child(inner)
            },
        )
    }
}

/// One text element of a field, addressable by `id` (`debug_id` and `test_id`).
fn field_text(
    text: OptText,
    id: &str,
    slot: &'static str,
    class: impl Fn() -> StyleSpec + 'static,
) -> TextView {
    Text(move || text.get().unwrap_or(Cow::Borrowed("")))
        .debug_id(id.to_owned())
        .test_id(id.to_owned())
        .data_slot(slot)
        .class(class)
}
