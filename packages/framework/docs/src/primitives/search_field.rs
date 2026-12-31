//! [`SearchField`]: one native search input with a leading magnifier, an optional trailing clear
//! button, Escape-to-clear, and an optional submit action. The sidebar filter, the [`FilterBar`]
//! of the modules directory, and the crate API filter all compose it, so the icon and the text
//! inset that keeps typed text and the placeholder clear of it live in one place.
//!
//! [`FilterBar`]: crate::FilterBar

use std::rc::Rc;

use nativeview_abi::FlexJustify;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, PointerEvents};
use nativeview_ui::parts::InteractionProps;
use nativeview_ui::{use_theme, with_input_states, NativeTextInput};
use nativeview_view::{AriaProps, Node, Show};

use crate::render::focusable_mod;
use crate::shell::icons;
use crate::tokens::{control_radius, icon, quiet_row, surface};

/// Magnifier glyph size and its start inset.
const ICON: f32 = 14.0;
const ICON_INSET: f32 = 10.0;
/// Text inset on the icon side: the icon plus the gap after it.
const TEXT_INSET_START: f32 = ICON_INSET + ICON + 8.0;
/// Clear button edge and its end inset.
const CLEAR: f32 = 24.0;
const CLEAR_INSET: f32 = 4.0;

/// A search input with a leading magnifier (`input_id` is its id and test id).
pub(crate) struct SearchField {
    input_id: String,
    placeholder: String,
    height: f32,
    value: Rc<dyn Fn() -> String>,
    set: Rc<dyn Fn(String)>,
    on_submit: Option<Rc<dyn Fn()>>,
    clear_test_id: Option<String>,
}

impl SearchField {
    /// A `height`-tall field showing `value()` and reporting edits to `set`.
    pub(crate) fn new(
        input_id: impl Into<String>,
        placeholder: impl Into<String>,
        height: f32,
        value: impl Fn() -> String + 'static,
        set: impl Fn(String) + 'static,
    ) -> Self {
        Self {
            input_id: input_id.into(),
            placeholder: placeholder.into(),
            height,
            value: Rc::new(value),
            set: Rc::new(set),
            on_submit: None,
            clear_test_id: None,
        }
    }

    /// Runs `on_submit` on Enter.
    pub(crate) fn on_submit(mut self, on_submit: impl Fn() + 'static) -> Self {
        self.on_submit = Some(Rc::new(on_submit));
        self
    }

    /// Shows a trailing clear button (`test_id`) while the field holds text.
    pub(crate) fn clear_button(mut self, test_id: impl Into<String>) -> Self {
        self.clear_test_id = Some(test_id.into());
        self
    }

    /// The field: a positioned box the caller sizes, holding the input and its glyphs.
    pub(crate) fn build(self) -> Node {
        let Self { input_id, placeholder, height, value, set, on_submit, clear_test_id } = self;
        let end_inset = if clear_test_id.is_some() { CLEAR_INSET + CLEAR + 2.0 } else { ICON_INSET };
        let (value_in, set_in, set_key) = (Rc::clone(&value), Rc::clone(&set), Rc::clone(&set));
        let value_key = Rc::clone(&value);
        let mut input = NativeTextInput::new()
            .id(input_id.clone())
            .test_id(input_id)
            .accessibility_role(AriaRole::SearchBox)
            .accessibility_label(placeholder.clone())
            .placeholder(placeholder)
            .value(move || value_in())
            .nv_style(move || {
                let theme = use_theme();
                let bg = surface::elevated(&theme);
                Some(with_input_states(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .height_px(height)
                        .padding_left(TEXT_INSET_START)
                        .padding_right(end_inset)
                        .radius(control_radius(&theme))
                        .border(1.0, theme.border.default)
                        .bg(bg)
                        .color(theme.text.primary)
                        .font_size(theme.typography.ui.size),
                    &theme,
                    bg,
                    false,
                    false,
                ))
            })
            .on_change(move |next: String| set_in(next))
            .on_key_down(Rc::new(move |cx| {
                if matches!(cx.event().key(), "Escape" | "Esc") && !value_key().is_empty() {
                    cx.stop_propagation();
                    set_key(String::new());
                }
            }));
        if let Some(submit) = on_submit {
            input = input.on_submit(move |_| submit());
        }
        let glyph_top = ((height - ICON) * 0.5).max(0.0);
        let clear_top = ((height - CLEAR) * 0.5).max(0.0);
        let clear = clear_test_id.map(|test_id| {
            Show::new(
                move || !value().is_empty(),
                move || {
                    let set = Rc::clone(&set);
                    Node::new()
                        .test_id(test_id.clone())
                        .aria(AriaProps::new().role(AriaRole::Button).label("Clear filter"))
                        .with(focusable_mod())
                        .with(InteractionProps::new().keep_focus_on_press(true))
                        .style(move || {
                            let theme = use_theme();
                            quiet_row(&theme)
                                .position_absolute()
                                .inset_right_px(CLEAR_INSET)
                                .inset_top_px(clear_top)
                                .width_px(CLEAR)
                                .height_px(CLEAR)
                                .justify_content(FlexJustify::Center)
                        })
                        .on_press(move |_| set(String::new()))
                        .child(icon(icons::X, ICON, |t| t.text.secondary))
                },
            )
        });
        Node::new()
            .style(TypedStyle::new().position_relative().flex_row())
            .child(input)
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .position_absolute()
                            .inset_left_px(ICON_INSET)
                            .inset_top_px(glyph_top)
                            .pointer_events(PointerEvents::None),
                    )
                    .child(icon(icons::SEARCH, ICON, |t| t.text.tertiary)),
            )
            .child(clear)
    }
}
