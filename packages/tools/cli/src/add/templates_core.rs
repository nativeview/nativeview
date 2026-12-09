//! Built-in copy-in Rust component recipe templates: `button`, `badge`, `card`, `input`, `switch`.

/// Copy-in template for `button.rs`.
pub(crate) const BUTTON_TEMPLATE: &str = r#"//! Copy-in Button recipe and thin wrapper over `nativeview_ui::Pressable`.

use nativeview_reactive::Callback;
use nativeview_style::{recipe, tw, SlotRecipe, StyleSpec};
use nativeview_view::{
    component, use_style_env, use_theme_values, view, AnyView, Node, OptTextProp, Prop, View,
};

recipe! {
    /// Multi-part slot recipe for [`UiButton`].
    pub struct ButtonRecipe {
        slots: { root, label },
        base: {
            root: "inline-flex flex-row items-center justify-center gap-2 rounded-md cursor-pointer focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:opacity-50 disabled:pointer-events-none",
            label: "font-semibold text-center shrink min-w-0",
        },
        variants: {
            variant: {
                Primary => {
                    root: "bg-primary hover:bg-primary/90 active:bg-primary/80",
                    label: "text-primary-foreground",
                },
                Secondary => {
                    root: "bg-secondary border border-border hover:bg-secondary/80",
                    label: "text-secondary-foreground",
                },
                Outline => {
                    root: "bg-background border border-input hover:bg-accent",
                    label: "text-foreground hover:text-accent-foreground",
                },
                Ghost => {
                    root: "hover:bg-accent",
                    label: "text-foreground",
                },
                Destructive => {
                    root: "bg-destructive hover:bg-destructive/90 active:bg-destructive/80",
                    label: "text-destructive-foreground",
                },
            },
            size: {
                Sm => { root: "min-h-8 px-3 py-1", label: "text-xs" },
                Md => { root: "min-h-9 px-4 py-2", label: "text-sm" },
                Lg => { root: "min-h-11 px-6 py-2.5", label: "text-base" },
            },
            loading: bool {
                true => { root: "opacity-70 pointer-events-none" },
            },
        },
        default_variants: {
            variant: Primary,
            size: Md,
            loading: false,
        },
    }
}

/// Thin recipe-styled button wrapper delegating keyboard, ARIA, and press handling to
/// `nativeview_ui::Pressable`.
#[component]
pub fn UiButton(
    #[prop(default)] variant: ButtonRecipeVariant,
    #[prop(default)] size: ButtonRecipeSize,
    #[prop(default = false)] loading: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    #[prop(default)] slots: ButtonRecipeSlots,
    children: AnyView,
) -> impl View {
    let props = ButtonRecipeProps::default()
        .variant(variant)
        .size(size)
        .loading(loading);
    let merged_overrides = ButtonRecipeSlots {
        root: slots.root.merge(class).merge(tw!("select-none")),
        label: slots.label,
    };
    let resolved_slots = ButtonRecipe.resolve_specs(&props, &merged_overrides);
    let root_spec = resolved_slots.root;
    let label_spec = resolved_slots.label;

    let root_style = move || {
        let theme = use_theme_values();
        let env = use_style_env();
        Some(root_spec.resolve(&theme, &env))
    };

    view! {
        nativeview_ui::Pressable(
            disabled: disabled,
            loading: loading,
            on_press: on_press,
            accessibility_label: accessibility_label,
            test_id: test_id,
            nv_style: root_style,
        ) {
            Node::new()
                .data_slot("button-label")
                .class(label_spec)
                .children(children)
        }
    }
}
"#;

/// Copy-in template for `badge.rs`.
pub(crate) const BADGE_TEMPLATE: &str = r#"//! Copy-in Badge recipe and thin accessible status badge component.

use nativeview_abi::AriaRole;
use nativeview_style::{recipe, tw, SlotRecipe, StyleSpec};
use nativeview_view::{component, AriaProps, Node, OptTextProp, Text, TextProp, View};

recipe! {
    /// Multi-part slot recipe for [`UiBadge`].
    pub struct BadgeRecipe {
        slots: { root, label },
        base: {
            root: "inline-flex flex-row items-center justify-center rounded-full border px-2.5 py-0.5",
            label: "text-xs font-semibold tracking-tight",
        },
        variants: {
            variant: {
                Default => {
                    root: "bg-primary border-transparent",
                    label: "text-primary-foreground",
                },
                Secondary => {
                    root: "bg-secondary border-transparent",
                    label: "text-secondary-foreground",
                },
                Outline => {
                    root: "bg-transparent border-border",
                    label: "text-foreground",
                },
                Destructive => {
                    root: "bg-destructive border-transparent",
                    label: "text-destructive-foreground",
                },
            },
            subtle: bool {
                true => {
                    root: "bg-muted border-border",
                    label: "text-muted-foreground",
                },
            },
        },
        default_variants: {
            variant: Default,
            subtle: false,
        },
    }
}

/// Thin recipe-styled status badge built directly on `nativeview_view::Node` and `Text`.
#[component]
pub fn UiBadge(
    label: TextProp,
    #[prop(default)] variant: BadgeRecipeVariant,
    #[prop(default = false)] subtle: bool,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    #[prop(default)] slots: BadgeRecipeSlots,
) -> impl View {
    let props = BadgeRecipeProps::default().variant(variant).subtle(subtle);
    let overrides = BadgeRecipeSlots {
        root: slots.root.merge(class).merge(tw!("shrink-0")),
        label: slots.label,
    };
    let resolved = BadgeRecipe.resolve_specs(&props, &overrides);

    let mut aria = AriaProps::new().role(AriaRole::Status);
    if let Some(a11y) = accessibility_label.get() {
        aria = aria.label(a11y.into_owned());
    }

    Node::new()
        .data_slot("badge-root")
        .test_id(test_id)
        .aria(aria)
        .class(resolved.root)
        .children(Text(label).data_slot("badge-label").class(resolved.label))
}
"#;

/// Copy-in template for `card.rs`.
pub(crate) const CARD_TEMPLATE: &str = r#"//! Copy-in Card recipe with structured root, header, title, description, body, and footer slots.

use nativeview_style::{recipe, tw, SlotRecipe, StyleSpec};
use nativeview_view::{component, AnyView, Node, OptTextProp, Text, View};

recipe! {
    /// Multi-part slot recipe for [`UiCard`].
    pub struct CardRecipe {
        slots: { root, header, title, description, body, footer },
        base: {
            root: "flex flex-col rounded-lg bg-card text-card-foreground border border-border overflow-hidden",
            header: "flex flex-col gap-1.5 px-6 pt-6 pb-2",
            title: "text-lg font-semibold tracking-tight text-card-foreground",
            description: "text-sm text-muted-foreground",
            body: "flex flex-col gap-3 px-6 py-4",
            footer: "flex flex-row items-center justify-end gap-2 px-6 pt-2 pb-6",
        },
        variants: {
            variant: {
                Default => { root: "shadow-sm" },
                Elevated => { root: "shadow-md" },
                Outline => { root: "bg-background shadow-none" },
                Subtle => { root: "bg-muted border-transparent shadow-none" },
            },
            compact: bool {
                true => {
                    header: "px-4 pt-4 pb-1",
                    body: "px-4 py-3",
                    footer: "px-4 pt-1 pb-4",
                },
            },
        },
        default_variants: {
            variant: Default,
            compact: false,
        },
    }
}

/// Recipe-styled card surface with optional header title/description and body children.
#[component]
pub fn UiCard(
    #[prop(default)] variant: CardRecipeVariant,
    #[prop(default = false)] compact: bool,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] description: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    #[prop(default)] slots: CardRecipeSlots,
    children: AnyView,
) -> impl View {
    let props = CardRecipeProps::default()
        .variant(variant)
        .compact(compact);
    let overrides = CardRecipeSlots {
        root: slots.root.merge(class).merge(tw!("min-w-0")),
        ..slots
    };
    let resolved = CardRecipe.resolve_specs(&props, &overrides);

    let title_text = title.get();
    let desc_text = description.get();
    let has_header = title_text.is_some() || desc_text.is_some();

    let header_view = has_header.then(|| {
        let mut header = Node::new().data_slot("card-header").class(resolved.header);
        if let Some(t) = title_text {
            header = header.children(Text(t.into_owned()).data_slot("card-title").class(resolved.title));
        }
        if let Some(d) = desc_text {
            header = header.children(
                Text(d.into_owned())
                    .data_slot("card-description")
                    .class(resolved.description),
            );
        }
        header
    });

    Node::new()
        .data_slot("card-root")
        .test_id(test_id)
        .class(resolved.root)
        .children((
            header_view,
            Node::new()
                .data_slot("card-body")
                .class(resolved.body)
                .children(children),
        ))
}
"#;

/// Copy-in template for `input.rs`.
pub(crate) const INPUT_TEMPLATE: &str = r#"//! Copy-in Input recipe and thin wrapper over `nativeview_ui::Input`.

use nativeview_reactive::Callback;
use nativeview_style::{recipe, tw, SlotRecipe, StyleSpec};
use nativeview_view::{
    component, use_style_env, use_theme_values, view, Node, OptTextProp, Prop, TextProp, View,
};

recipe! {
    /// Multi-part slot recipe for [`UiInput`].
    pub struct InputRecipe {
        slots: { root, field },
        base: {
            root: "flex flex-col gap-1.5 w-full",
            field: "w-full rounded-md border border-input bg-background text-foreground focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50",
        },
        variants: {
            size: {
                Sm => { field: "min-h-8 px-2.5 py-1 text-xs" },
                Md => { field: "min-h-9 px-3 py-1.5 text-sm" },
                Lg => { field: "min-h-11 px-3.5 py-2 text-base" },
            },
            invalid: bool {
                true => { field: "border-destructive focus-visible:ring-destructive" },
            },
        },
        default_variants: {
            size: Md,
            invalid: false,
        },
    }
}

/// Thin recipe-styled input wrapper delegating text editing, IME, and form ARIA wiring to
/// `nativeview_ui::Input`.
#[component]
pub fn UiInput(
    #[prop(default)] value: TextProp,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(default)] size: InputRecipeSize,
    #[prop(default = false)] invalid: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_submit: Option<Callback<String>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    #[prop(default)] slots: InputRecipeSlots,
) -> impl View {
    let props = InputRecipeProps::default().size(size).invalid(invalid);
    let overrides = InputRecipeSlots {
        root: slots.root.merge(class).merge(tw!("min-w-0")),
        field: slots.field,
    };
    let resolved = InputRecipe.resolve_specs(&props, &overrides);
    let field_spec = resolved.field;

    let field_style = move || {
        let theme = use_theme_values();
        let env = use_style_env();
        Some(field_spec.resolve(&theme, &env))
    };

    Node::new()
        .data_slot("input-root")
        .class(resolved.root)
        .children(view! {
            nativeview_ui::Input(
                value: value,
                label: label,
                placeholder: placeholder,
                helper_text: helper_text,
                error: error,
                disabled: disabled,
                on_change: on_change,
                on_submit: on_submit,
                test_id: test_id,
                nv_style: field_style,
            )
        })
}
"#;

/// Copy-in template for `switch.rs`.
pub(crate) const SWITCH_TEMPLATE: &str = r#"//! Copy-in Switch recipe and thin wrapper over `nativeview_ui::Switch`.

use nativeview_reactive::Callback;
use nativeview_style::{recipe, tw, SlotRecipe, StyleSpec};
use nativeview_view::{
    component, use_style_env, use_theme_values, view, OptTextProp, Prop, View,
};

recipe! {
    /// Multi-part slot recipe for [`UiSwitch`].
    pub struct SwitchRecipe {
        slots: { root },
        base: {
            root: "inline-flex flex-row items-center gap-2.5 rounded-md focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50",
        },
        variants: {
            size: {
                Sm => { root: "py-0.5 text-xs" },
                Md => { root: "py-1 text-sm" },
                Lg => { root: "py-1.5 text-base" },
            },
        },
        default_variants: {
            size: Md,
        },
    }
}

/// Thin recipe-styled toggle switch wrapper delegating ARIA switch semantics and keyboard toggling
/// to `nativeview_ui::Switch`.
#[component]
pub fn UiSwitch(
    #[prop(default = false)] checked: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] size: SwitchRecipeSize,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<bool>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    #[prop(default)] slots: SwitchRecipeSlots,
) -> impl View {
    let props = SwitchRecipeProps::default().size(size);
    let overrides = SwitchRecipeSlots {
        root: slots.root.merge(class).merge(tw!("cursor-pointer")),
    };
    let resolved = SwitchRecipe.resolve_specs(&props, &overrides);
    let root_spec = resolved.root;

    let root_style = move || {
        let theme = use_theme_values();
        let env = use_style_env();
        Some(root_spec.resolve(&theme, &env))
    };

    view! {
        nativeview_ui::Switch(
            checked: checked,
            disabled: disabled,
            label: label,
            on_change: on_change,
            accessibility_label: accessibility_label,
            test_id: test_id,
            nv_style: root_style,
        )
    }
}
"#;
