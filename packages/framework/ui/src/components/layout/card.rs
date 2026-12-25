//! Surface card container ([`Card`], [`CardVariant`]) and its semantic compound sections
//! ([`CardHeader`], [`CardTitle`], [`CardDescription`], [`CardContent`], [`CardFooter`]).

use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{ColorSchemeHint, Visual};
use nativeview_view::{
    component, table_effect, use_theme_values, AnyView, ModifierList, Node, OptProp, OptTextProp,
    Prop, View,
};

use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, CardRecipe, CardRecipeProps, CardSlots,
};

pub use crate::parts::CardVariant;

/// Elevated, outlined, or subtle surface card container with explicit full-property styling.
///
/// # Examples
///
/// ```
/// use nativeview_ui::{Card, CardVariant};
/// use nativeview_view::{view, IntoAnyView};
///
/// let _card = view! {
///     Card(variant: CardVariant::Outlined) {
///         "Account settings"
///     }
/// };
/// ```
#[component]
pub fn Card(
    #[prop(default)] variant: Prop<CardVariant>,
    #[prop(default)] padding: OptProp<f32>,
    #[prop(default)] gap: OptProp<f32>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: CardSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let variant = variant.into_copy();
    let padding = padding.into_copy();
    let gap = gap.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let slot_root = slots.root.clone();
    crate::parts::CardSlotsContext::provide(slots);

    let root_class = Prop::Derived(Box::new(move || {
        let props = CardRecipeProps {
            variant: variant.get(),
            ..CardRecipeProps::default()
        };
        let resolved = match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_card(&props)),
            None => CardRecipe.resolve_slots(&props),
        };
        merge_slot_and_class(resolved.root, slot_root.clone(), class.get())
    }));

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("card-root")
        .with(with)
        .class(root_class)
        .with(table_effect(
            move || {
                if let Some(s) = nv_style.get() {
                    if (s.style_mask().bits() & nativeview_style::S_COLOR_SCHEME) != 0 {
                        return s.style().color_scheme;
                    }
                }
                if use_theme_values().is_dark {
                    ColorSchemeHint::Dark
                } else {
                    ColorSchemeHint::Light
                }
            },
            |tx, id, hint| {
                tx.edit::<Visual>(id).color_scheme(*hint);
            },
        ));
    if padding.is_reactive()
        || gap.is_reactive()
        || nv_style.is_reactive()
        || padding.get().is_some()
        || gap.get().is_some()
        || nv_style.get().is_some()
    {
        node = node.style(move || {
            let mut style = TypedStyle::new();
            if let Some(p) = padding.get() {
                style = style.padding(p);
            }
            if let Some(g) = gap.get() {
                style = style.gap(g);
            }
            style.merge_opt(nv_style.get().as_ref())
        });
    }
    node.child(children)
}

fn card_section(
    data_slot: &'static str,
    slot_picker: fn(CardSlots) -> StyleSpec,
    class: Prop<StyleSpec>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
    test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let class = class.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let slot_override = crate::parts::CardSlotsContext::try_use()
        .map(slot_picker)
        .unwrap_or_default();
    Node::new()
        .test_id(test_id)
        .data_slot(data_slot)
        .with(with)
        .class(move || {
            let props = CardRecipeProps::default();
            let resolved = match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_card(&props)),
                None => CardRecipe.resolve_slots(&props),
            };
            merge_slot_and_class(slot_picker(resolved), slot_override.clone(), class.get())
        })
        .style_opt(nv_style)
        .child(children)
}

/// Top header container inside a [`Card`], styled by [`CardRecipe`]'s `header` slot.
#[component]
pub fn CardHeader(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    card_section("card-header", |s| s.header, class, nv_style, with, test_id, children)
}

/// Title container inside a [`CardHeader`], styled by [`CardRecipe`]'s `title` slot.
#[component]
pub fn CardTitle(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    card_section("card-title", |s| s.title, class, nv_style, with, test_id, children)
}

/// Subtitle / supporting description inside a [`CardHeader`], styled by [`CardRecipe`]'s
/// `description` slot.
#[component]
pub fn CardDescription(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    card_section("card-description", |s| s.description, class, nv_style, with, test_id, children)
}

/// Main body container inside a [`Card`], styled by [`CardRecipe`]'s `content` slot.
#[component]
pub fn CardContent(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    card_section("card-content", |s| s.content, class, nv_style, with, test_id, children)
}

/// Action footer row inside a [`Card`], styled by [`CardRecipe`]'s `footer` slot.
#[component]
pub fn CardFooter(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    card_section("card-footer", |s| s.footer, class, nv_style, with, test_id, children)
}
