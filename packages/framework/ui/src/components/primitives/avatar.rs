//! [`Avatar`]: a person as a picture or as the initials of their name, and [`AvatarGroup`]: several
//! of them, for example who is here right now.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, AnyView, AriaProps, KeyedRemount, ModifierList, Node, OptProp, OptTextProp, Prop, Text,
    TextProp, View,
};

use crate::theme::use_theme;

/// The first letters of the first and the last word of `name`, in upper case.
///
/// Words that begin with no letter or digit do not count, such as a remark in brackets. Scripts
/// without upper case give one letter: two of them side by side are no initials there, and Arabic
/// ones would join.
#[must_use]
pub fn initials(name: &str) -> String {
    let mut letters = name.split_whitespace().filter_map(|word| word.chars().next()).filter(|c| c.is_alphanumeric());
    let Some(first) = letters.next() else {
        return String::new();
    };
    let mut out = upper(first).to_string();
    if first.is_uppercase() || first.is_lowercase() {
        out.extend(letters.next_back().map(upper));
    }
    out
}

/// `ß` and its like have an upper case of two letters, which is no initial.
fn upper(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

fn circle(size: f32) -> TypedStyle {
    TypedStyle::row()
        .align(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .position_relative()
        .flex_shrink(0.0)
        .width_px(size)
        .height_px(size)
        .radius(size / 2.0)
        .overflow_clip()
}

/// Text that fits into a circle of `size`.
fn lettering(size: f32) -> TypedStyle {
    TypedStyle::new().font_size(size * 0.4).line_height_ratio(1.0).font_weight(600)
}

/// A person in a circle: the initials of `name`, and `picture` over them.
///
/// The initials stand there from the first frame and stay when the picture does not load, so
/// nothing flickers and nothing is missing. Give the picture an empty `alt`: the avatar itself says
/// the name. Where the name stands beside it anyway, set `decorative`, or it is read out twice.
///
/// ```rust
/// use nativeview_ui::Avatar;
///
/// let ada = Avatar::builder().name("Ada Lovelace").size(40.0).build();
/// # let _ = ada;
/// ```
#[component]
pub fn Avatar(
    name: TextProp,
    /// Diameter in logical pixels.
    #[prop(default = 32.0)] size: Prop<f32>,
    /// Fills the circle, for example an `Image`.
    #[prop(optional, strip_option)] picture: Option<AnyView>,
    #[prop(default = false)] decorative: Prop<bool>,
    /// Said instead of the name.
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let (name, size) = (name.into_copy(), size.into_copy());
    let (decorative, label, nv_style) = (decorative.into_copy(), accessibility_label.into_copy(), nv_style.into_copy());
    let role = OptProp::Derived(Box::new(move || (!decorative.get()).then_some(AriaRole::Image)));
    let label = OptTextProp::Derived(Box::new(move || {
        (!decorative.get()).then(|| label.get().unwrap_or_else(|| name.get()))
    }));
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("avatar")
        .with(with)
        .aria(AriaProps::new().role(role).label(label).hidden(move || decorative.get()))
        .style(move || {
            let accent = use_theme().status.accent;
            circle(size.get()).bg(accent.solid).color(accent.on_solid).merge_opt(nv_style.get().as_ref())
        })
        .child(
            // The label of the avatar says it; letters would be spelled out.
            Text(move || initials(&name.get())).aria(AriaProps::new().hidden(true)).style(move || lettering(size.get())),
        );
    if let Some(picture) = picture {
        node = node.child(
            Node::new()
                .aria(AriaProps::new().hidden(true))
                .style(TypedStyle::row().position_absolute().inset_top_px(0.0).inset_left_px(0.0).width_pct(100.0).height_pct(100.0))
                .child(picture),
        );
    }
    node
}

/// People side by side, overlapping, with the number of those there is no room for.
///
/// Assistive technology hears one group with every name, not a row of pictures. Without people the
/// group is not there at all.
///
/// ```rust
/// use nativeview_ui::AvatarGroup;
///
/// let here = AvatarGroup::builder().names(vec!["Ada Lovelace".into(), "Alan Turing".into()]).build();
/// # let _ = here;
/// ```
#[component]
pub fn AvatarGroup(
    names: Prop<Vec<Cow<'static, str>>>,
    /// How many circles there are at most, the number at the end included.
    #[prop(default = 4)] max: Prop<usize>,
    /// Diameter of a circle in logical pixels.
    #[prop(default = 32.0)] size: Prop<f32>,
    /// Said instead of the names.
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let (names, max, size) = (names.into_copy(), max.into_copy(), size.into_copy());
    let (label, test_id, nv_style) = (accessibility_label.into_copy(), test_id.into_copy(), nv_style.into_copy());
    KeyedRemount::new(
        move || (names.get(), max.get(), size.get()),
        move |(names, max, size): &(Vec<Cow<'static, str>>, usize, f32)| {
            if names.is_empty() {
                return AnyView::new(());
            }
            let size = *size;
            let (shown, more) = room(names.len(), *max);
            let mut circles: Vec<AnyView> = names[..shown]
                .iter()
                .enumerate()
                .map(|(at, name)| {
                    AnyView::new(
                        Avatar::builder()
                            .name(name.clone())
                            .size(size)
                            .decorative(true)
                            .nv_style(move || apart(size, at))
                            .build(),
                    )
                })
                .collect();
            if more > 0 {
                circles.push(AnyView::new(
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            circle(size).bg(theme.surface.sunken).color(theme.text.primary).merge_opt(Some(&apart(size, shown)))
                        })
                        .child(Text(format!("+{more}")).style(lettering(size))),
                ));
            }
            let all = names.join(", ");
            AnyView::new(
                Node::new()
                    .test_id(OptTextProp::Derived(Box::new(move || test_id.get())))
                    .data_slot("avatar-group")
                    .aria(AriaProps::new().role(AriaRole::Image).label(move || label.get().unwrap_or_else(|| Cow::Owned(all.clone()))))
                    .style(move || TypedStyle::row().align(FlexAlign::Center).merge_opt(nv_style.get().as_ref()))
                    .child(Node::new().aria(AriaProps::new().hidden(true)).style(TypedStyle::row()).child(AnyView::new(circles))),
            )
        },
    )
}

/// How many of `count` people have a circle of their own, and the number for the last one. A last
/// circle saying "+1" would take the room of the person it stands for.
fn room(count: usize, max: usize) -> (usize, usize) {
    let max = max.max(1);
    if count <= max { (count, 0) } else { (max - 1, count - (max - 1)) }
}

/// The edge that keeps overlapping circles apart, and the overlap.
fn apart(size: f32, at: usize) -> TypedStyle {
    let style = TypedStyle::new().border(2.0, use_theme().surface.base);
    if at == 0 { style } else { style.margin_inline_start(-size * 0.25) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_are_the_first_and_the_last_word() {
        for (name, expected) in [
            ("Ada Lovelace", "AL"),
            ("ada maria king of lovelace", "AL"),
            ("Cher", "C"),
            ("  Ada   Lovelace  ", "AL"),
            ("Ada Lovelace (guest)", "AL"),
            ("Élodie Ångström", "ÉÅ"),
            ("ßa Test", "ßT"),
            ("3 Musketeers", "3"),
            ("山田 太郎", "山"),
            ("محمد علي", "م"),
            ("🙂 Ada", "A"),
            ("", ""),
            (" - ", ""),
        ] {
            assert_eq!(initials(name), expected, "{name:?}");
        }
    }

    #[test]
    fn nobody_is_replaced_by_a_number_that_says_one() {
        assert_eq!(room(0, 4), (0, 0));
        assert_eq!(room(4, 4), (4, 0));
        assert_eq!(room(5, 4), (3, 2));
        assert_eq!(room(100, 4), (3, 97));
        assert_eq!(room(3, 1), (0, 3));
        assert_eq!(room(3, 0), (0, 3), "at least the number shows");
        for (count, max) in (0..40).flat_map(|count| (0..8).map(move |max| (count, max))) {
            let (shown, more) = room(count, max);
            assert_eq!(shown + more, count);
            assert_ne!(more, 1, "{count} of {max}");
        }
    }
}
