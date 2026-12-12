//! Built-in copy-in Rust component templates: core controls (`button`, `badge`, `card`, `input`,
//! `separator`, `progress`, `gauge`, `checkbox`, `switch`), built on `nativeview_primitives`.

pub(crate) const BUTTON_TEMPLATE: &str = r#"//! Copy-in Button recipe over `nativeview_primitives::Pressable`.

use nativeview_primitives::Pressable;
use nativeview_reactive::Callback;
use nativeview_style::{recipe, tw, StyleSpec};
use nativeview_view::{component, AnyView, OptTextProp, Prop, View};

recipe! {
    pub struct ButtonRecipe {
        slots: { root },
        base: {
            root: "inline-flex flex-row items-center justify-center gap-2 rounded-md text-sm font-medium cursor-pointer focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:opacity-50 disabled:pointer-events-none select-none",
        },
        variants: {
            variant: {
                Default => { root: "bg-primary text-primary-foreground hover:bg-primary/90 active:bg-primary/80" },
                Secondary => { root: "bg-secondary text-secondary-foreground border border-border hover:bg-secondary/80" },
                Outline => { root: "bg-background text-foreground border border-input hover:bg-accent hover:text-accent-foreground" },
                Ghost => { root: "text-foreground hover:bg-accent hover:text-accent-foreground" },
                Destructive => { root: "bg-destructive text-destructive-foreground hover:bg-destructive/90" },
            },
            size: {
                Sm => { root: "min-h-8 px-3 py-1 text-xs" },
                Md => { root: "min-h-9 px-4 py-2 text-sm" },
                Lg => { root: "min-h-11 px-6 py-2.5 text-base" },
                Icon => { root: "w-9 h-9 p-0" },
            },
        },
        default_variants: { variant: Default, size: Md },
    }
}

#[component]
pub fn Button(
    #[prop(default)] variant: ButtonRecipeVariant,
    #[prop(default)] size: ButtonRecipeSize,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let props = ButtonRecipeProps::default().variant(variant).size(size);
    let resolved = ButtonRecipe.resolve_specs(&props, &ButtonRecipeSlots { root: class });
    let mut b = Pressable::builder()
        .disabled(disabled)
        .accessibility_label(accessibility_label)
        .test_id(test_id)
        .data_slot("button")
        .class(resolved.root)
        .children(children);
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}
"#;

pub(crate) const BADGE_TEMPLATE: &str = r#"//! Copy-in Badge recipe (`Badge`).

use nativeview_style::{recipe, StyleSpec};
use nativeview_view::{component, AnyView, Node, View};

recipe! {
    pub struct BadgeRecipe {
        slots: { root },
        base: {
            root: "inline-flex flex-row items-center rounded-full border px-2.5 py-0.5 text-xs font-semibold",
        },
        variants: {
            variant: {
                Default => { root: "border-transparent bg-primary text-primary-foreground" },
                Secondary => { root: "border-transparent bg-secondary text-secondary-foreground" },
                Outline => { root: "border-border text-foreground" },
                Destructive => { root: "border-transparent bg-destructive text-destructive-foreground" },
            },
        },
        default_variants: { variant: Default },
    }
}

#[component]
pub fn Badge(
    #[prop(default)] variant: BadgeRecipeVariant,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let props = BadgeRecipeProps::default().variant(variant);
    let resolved = BadgeRecipe.resolve_specs(&props, &BadgeRecipeSlots { root: class });
    Node::new().data_slot("badge").class(resolved.root).child(children)
}
"#;

pub(crate) const CARD_TEMPLATE: &str = r#"//! Copy-in compound Card (`Card`, `CardHeader`, `CardTitle`, `CardDescription`, `CardContent`, `CardFooter`).

use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, Node, View};

#[component]
pub fn Card(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    Node::new()
        .data_slot("card")
        .class(tw!("flex-col rounded-lg border border-border bg-card text-card-foreground shadow-sm").merge(class))
        .child(children)
}

#[component]
pub fn CardHeader(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    Node::new()
        .data_slot("card-header")
        .class(tw!("flex-col gap-1.5 p-6").merge(class))
        .child(children)
}

#[component]
pub fn CardTitle(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    Node::new()
        .data_slot("card-title")
        .class(tw!("text-lg font-semibold leading-none tracking-tight text-card-foreground").merge(class))
        .child(children)
}

#[component]
pub fn CardDescription(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    Node::new()
        .data_slot("card-description")
        .class(tw!("text-sm text-muted-foreground").merge(class))
        .child(children)
}

#[component]
pub fn CardContent(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    Node::new()
        .data_slot("card-content")
        .class(tw!("p-6 pt-0").merge(class))
        .child(children)
}

#[component]
pub fn CardFooter(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    Node::new()
        .data_slot("card-footer")
        .class(tw!("flex-row items-center gap-2 p-6 pt-0").merge(class))
        .child(children)
}
"#;

pub(crate) const INPUT_TEMPLATE: &str = r#"//! Copy-in Input recipe over `nativeview_ui::NativeTextInput`.

use nativeview_reactive::Callback;
use nativeview_style::{recipe, StyleSpec};
use nativeview_view::{component, OptTextProp, Prop, TextProp, View};

recipe! {
    pub struct InputRecipe {
        slots: { field },
        base: {
            field: "w-full rounded-md border border-input bg-background px-3 py-2 text-sm text-foreground focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50",
        },
        variants: {
            invalid: bool {
                true => { field: "border-destructive focus-visible:ring-destructive" },
            },
        },
        default_variants: { invalid: false },
    }
}

#[component]
pub fn Input(
    #[prop(default)] value: TextProp,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] invalid: bool,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(default)] class: StyleSpec,
) -> impl View {
    let props = InputRecipeProps::default().invalid(invalid);
    let resolved = InputRecipe.resolve_specs(&props, &InputRecipeSlots { field: class });
    let mut b = nativeview_ui::NativeTextInput::builder()
        .value(value)
        .placeholder(placeholder)
        .disabled(disabled)
        .class(resolved.field);
    if let Some(cb) = on_change {
        b = b.on_change(cb);
    }
    b.build()
}
"#;

pub(crate) const SEPARATOR_TEMPLATE: &str = r#"//! Copy-in Separator component (`Separator`).

use nativeview_style::{tw, StyleSpec};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{component, AriaProps, Node, View};

#[component]
pub fn Separator(
    #[prop(default = false)] vertical: bool,
    #[prop(default)] class: StyleSpec,
) -> impl View {
    let base = if vertical {
        tw!("w-[1px] self-stretch bg-border shrink-0")
    } else {
        tw!("h-[1px] w-full bg-border shrink-0")
    };
    Node::new()
        .data_slot("separator")
        .aria(AriaProps::new().role(AriaRole::Separator))
        .class(base.merge(class))
}
"#;

pub(crate) const PROGRESS_TEMPLATE: &str = r#"//! Copy-in Progress bar component (`Progress`).

use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{component, AriaProps, Node, Prop, View};

#[component]
pub fn Progress(
    #[prop(default = 0.0)] value: Prop<f32>,
    #[prop(default = 100.0)] max: f32,
    #[prop(default)] class: StyleSpec,
) -> impl View {
    let val = value.into_copy();
    Node::new()
        .data_slot("progress")
        .aria(AriaProps::new().role(AriaRole::ProgressBar))
        .class(tw!("relative h-2 w-full overflow-hidden rounded-full bg-secondary").merge(class))
        .child(
            Node::new()
                .data_slot("progress-indicator")
                .class(tw!("h-full bg-primary"))
                .style(move || {
                    let pct = if max > 0.0 {
                        (val.get() / max * 100.0).clamp(0.0, 100.0)
                    } else {
                        0.0
                    };
                    TypedStyle::new().width_pct(pct)
                }),
        )
}
"#;

pub(crate) const GAUGE_TEMPLATE: &str = r#"//! Copy-in Gauge component (`Gauge`).

use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, Node, Prop, Text, View};

#[component]
pub fn Gauge(
    #[prop(default = 0.0)] value: Prop<f32>,
    #[prop(default = 100.0)] max: f32,
    #[prop(default)] class: StyleSpec,
) -> impl View {
    let val = value.into_copy();
    Node::new()
        .data_slot("gauge")
        .class(tw!("inline-flex flex-col items-center justify-center rounded-full border-4 border-primary p-4").merge(class))
        .child(Text(move || {
            let pct = if max > 0.0 { (val.get() / max * 100.0).clamp(0.0, 100.0) } else { 0.0 };
            format!("{pct:.0}%")
        }).class(tw!("text-sm font-semibold text-foreground")))
}
"#;

pub(crate) const CHECKBOX_TEMPLATE: &str = r#"//! Copy-in Checkbox over `nativeview_primitives::checkbox`.

use nativeview_primitives::checkbox::{self, State as CheckboxState};
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, OptProp, OptTextProp, Prop, Text, View};

#[component]
pub fn Checkbox(
    #[prop(default)] checked: OptProp<CheckboxState>,
    #[prop(default)] default_checked: CheckboxState,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_checked_change: Option<Callback<CheckboxState>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: StyleSpec,
) -> impl View {
    let mut b = checkbox::Root::builder()
        .checked(checked)
        .default_checked(default_checked)
        .disabled(disabled)
        .accessibility_label(accessibility_label)
        .class(tw!("inline-flex items-center justify-center h-4 w-4 rounded-sm border border-primary checked:bg-primary checked:text-primary-foreground focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50").merge(class))
        .children(AnyView::new(
            checkbox::Indicator::builder()
                .class(tw!("text-xs font-bold text-primary-foreground"))
                .children(ChildrenFn::new(|| AnyView::new(Text("✓"))))
                .build(),
        ));
    if let Some(cb) = on_checked_change {
        b = b.on_checked_change(cb);
    }
    b.build()
}
"#;

pub(crate) const SWITCH_TEMPLATE: &str = r#"//! Copy-in Switch over `nativeview_primitives::switch`.

use nativeview_primitives::switch;
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, OptProp, OptTextProp, Prop, View};

#[component]
pub fn Switch(
    #[prop(default)] checked: OptProp<bool>,
    #[prop(default = false)] default_checked: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_checked_change: Option<Callback<bool>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: StyleSpec,
) -> impl View {
    let mut b = switch::Root::builder()
        .checked(checked)
        .default_checked(default_checked)
        .disabled(disabled)
        .accessibility_label(accessibility_label)
        .class(tw!("inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full border-2 border-transparent bg-input checked:bg-primary focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50").merge(class))
        .children(AnyView::new(
            switch::Thumb::builder()
                .class(tw!("h-5 w-5 rounded-full bg-background shadow-sm"))
                .build(),
        ));
    if let Some(cb) = on_checked_change {
        b = b.on_checked_change(cb);
    }
    b.build()
}
"#;
