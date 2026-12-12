//! Built-in copy-in Rust component templates: overlays (`dialog`, `popover`, `sheet`, `select`,
//! `dropdown_menu`, `tooltip`, `hover_card`, `toast`) built directly on `nativeview_primitives`.

pub(crate) const DIALOG_TEMPLATE: &str = r#"//! Copy-in compound Dialog over `nativeview_primitives::dialog`.

use nativeview_primitives::dialog;
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, Node, OptProp, View};

#[component]
pub fn Dialog(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    children: AnyView,
) -> impl View {
    let mut b = dialog::Root::builder()
        .open(open)
        .default_open(default_open)
        .children(children);
    if let Some(cb) = on_open_change {
        b = b.on_open_change(cb);
    }
    b.build()
}

#[component]
pub fn DialogTrigger(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    dialog::Trigger::builder().class(class).children(children).build()
}

#[component]
pub fn DialogContent(#[prop(default)] class: StyleSpec, children: ChildrenFn) -> impl View {
    dialog::Content::builder()
        .class(tw!("flex-col gap-4 rounded-lg border border-border bg-background p-6 shadow-lg max-w-lg w-full").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn DialogHeader(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    Node::new().data_slot("dialog-header").class(tw!("flex-col gap-1.5").merge(class)).child(children)
}

#[component]
pub fn DialogTitle(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    dialog::Title::builder()
        .class(tw!("text-lg font-semibold leading-none tracking-tight text-foreground").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn DialogDescription(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    dialog::Description::builder()
        .class(tw!("text-sm text-muted-foreground").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn DialogFooter(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    Node::new().data_slot("dialog-footer").class(tw!("flex-row justify-end gap-2").merge(class)).child(children)
}

#[component]
pub fn DialogClose(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    dialog::Close::builder().class(class).children(children).build()
}
"#;

pub(crate) const POPOVER_TEMPLATE: &str = r#"//! Copy-in compound Popover over `nativeview_primitives::popover`.

use nativeview_primitives::popover;
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, OptProp, View};

#[component]
pub fn Popover(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    children: AnyView,
) -> impl View {
    let mut b = popover::Root::builder()
        .open(open)
        .default_open(default_open)
        .children(children);
    if let Some(cb) = on_open_change {
        b = b.on_open_change(cb);
    }
    b.build()
}

#[component]
pub fn PopoverTrigger(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    popover::Trigger::builder().class(class).children(children).build()
}

#[component]
pub fn PopoverContent(#[prop(default)] class: StyleSpec, children: ChildrenFn) -> impl View {
    popover::Content::builder()
        .class(tw!("rounded-md border border-border bg-popover p-4 text-popover-foreground shadow-md").merge(class))
        .children(children)
        .build()
}
"#;

pub(crate) const SHEET_TEMPLATE: &str = r#"//! Copy-in compound Sheet over `nativeview_primitives::sheet`.

use nativeview_primitives::sheet::{self, SheetSide};
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, OptProp, View};

#[component]
pub fn Sheet(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default)] side: SheetSide,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    children: AnyView,
) -> impl View {
    let mut b = sheet::Root::builder()
        .open(open)
        .default_open(default_open)
        .side(side)
        .children(children);
    if let Some(cb) = on_open_change {
        b = b.on_open_change(cb);
    }
    b.build()
}

#[component]
pub fn SheetTrigger(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    sheet::Trigger::builder().class(class).children(children).build()
}

#[component]
pub fn SheetContent(#[prop(default)] class: StyleSpec, children: ChildrenFn) -> impl View {
    sheet::Content::builder()
        .class(tw!("flex-col gap-4 border border-border bg-background p-6 shadow-lg").merge(class))
        .children(children)
        .build()
}
"#;

pub(crate) const SELECT_TEMPLATE: &str = r#"//! Copy-in compound Select over `nativeview_primitives::select` (with `PresentationPolicy`).

use nativeview_primitives::{select, PresentationPolicy};
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, OptProp, OptTextProp, View};

#[component]
pub fn Select(
    #[prop(default)] value: OptProp<Option<String>>,
    #[prop(default)] default_value: Option<String>,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<Option<String>>>,
    children: AnyView,
) -> impl View {
    let mut b = select::Root::builder()
        .value(value)
        .default_value(default_value)
        .presentation(presentation)
        .children(children);
    if let Some(cb) = on_value_change {
        b = b.on_value_change(cb);
    }
    b.build()
}

#[component]
pub fn SelectTrigger(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    select::Trigger::builder()
        .class(tw!("flex-row h-9 w-full items-center justify-between rounded-md border border-input bg-background px-3 py-2 text-sm focus-visible:ring-2 focus-visible:ring-ring").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn SelectValue(#[prop(default)] placeholder: OptTextProp, #[prop(default)] class: StyleSpec) -> impl View {
    select::Value::builder().placeholder(placeholder).class(class).build()
}

#[component]
pub fn SelectContent(#[prop(default)] class: StyleSpec, children: ChildrenFn) -> impl View {
    select::Content::builder()
        .class(tw!("flex-col gap-0.5 rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-md").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn SelectItem(#[prop(into)] value: String, #[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    select::Item::builder()
        .value(value)
        .class(tw!("flex-row items-center rounded-sm px-2 py-1.5 text-sm cursor-pointer hover:bg-accent selected:bg-accent selected:font-medium").merge(class))
        .children(children)
        .build()
}
"#;

pub(crate) const DROPDOWN_MENU_TEMPLATE: &str = r#"//! Copy-in DropdownMenu over `nativeview_primitives::menu`.

use nativeview_primitives::menu;
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, OptProp, View};

#[component]
pub fn DropdownMenu(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    children: AnyView,
) -> impl View {
    let mut b = menu::Root::builder()
        .open(open)
        .default_open(default_open)
        .children(children);
    if let Some(cb) = on_open_change {
        b = b.on_open_change(cb);
    }
    b.build()
}

#[component]
pub fn DropdownMenuTrigger(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    menu::Trigger::builder().class(class).children(children).build()
}

#[component]
pub fn DropdownMenuContent(#[prop(default)] class: StyleSpec, children: ChildrenFn) -> impl View {
    menu::Content::builder()
        .class(tw!("flex-col gap-0.5 min-w-32 rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-md").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn DropdownMenuItem(
    #[prop(optional, strip_option, into)] on_select: Option<Callback<()>>,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let mut b = menu::Item::builder()
        .class(tw!("flex-row items-center rounded-sm px-2 py-1.5 text-sm cursor-pointer hover:bg-accent hover:text-accent-foreground").merge(class))
        .children(children);
    if let Some(cb) = on_select {
        b = b.on_select(cb);
    }
    b.build()
}

#[component]
pub fn DropdownMenuSeparator(#[prop(default)] class: StyleSpec) -> impl View {
    menu::Separator::builder().class(tw!("my-1 h-[1px] bg-border").merge(class)).build()
}
"#;

pub(crate) const TOOLTIP_TEMPLATE: &str = r#"//! Copy-in Tooltip over `nativeview_primitives::tooltip`.

use nativeview_primitives::tooltip;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, View};

#[component]
pub fn Tooltip(children: AnyView) -> impl View {
    tooltip::Root::builder().children(children).build()
}

#[component]
pub fn TooltipTrigger(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    tooltip::Trigger::builder().class(class).children(children).build()
}

#[component]
pub fn TooltipContent(#[prop(default)] class: StyleSpec, children: ChildrenFn) -> impl View {
    tooltip::Content::builder()
        .class(tw!("rounded-md bg-primary px-3 py-1.5 text-xs text-primary-foreground shadow-md").merge(class))
        .children(children)
        .build()
}
"#;

pub(crate) const HOVER_CARD_TEMPLATE: &str = r#"//! Copy-in HoverCard over `nativeview_primitives::hover_card`.

use nativeview_primitives::hover_card;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, View};

#[component]
pub fn HoverCard(children: AnyView) -> impl View {
    hover_card::Root::builder().children(children).build()
}

#[component]
pub fn HoverCardTrigger(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    hover_card::Trigger::builder().class(class).children(children).build()
}

#[component]
pub fn HoverCardContent(#[prop(default)] class: StyleSpec, children: ChildrenFn) -> impl View {
    hover_card::Content::builder()
        .class(tw!("w-64 rounded-md border border-border bg-popover p-4 text-popover-foreground shadow-md").merge(class))
        .children(children)
        .build()
}
"#;

pub(crate) const TOAST_TEMPLATE: &str = r#"//! Copy-in Toast surface (`ToastCard`).

use nativeview_style::{recipe, StyleSpec};
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_view::{component, AnyView, AriaProps, Node, View};

recipe! {
    pub struct ToastRecipe {
        slots: { root },
        base: {
            root: "flex-row items-center justify-between gap-3 rounded-lg border p-4 shadow-lg",
        },
        variants: {
            variant: {
                Default => { root: "border-border bg-background text-foreground" },
                Destructive => { root: "border-destructive bg-destructive text-destructive-foreground" },
            },
        },
        default_variants: { variant: Default },
    }
}

#[component]
pub fn ToastCard(
    #[prop(default)] variant: ToastRecipeVariant,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let props = ToastRecipeProps::default().variant(variant);
    let resolved = ToastRecipe.resolve_specs(&props, &ToastRecipeSlots { root: class });
    Node::new()
        .data_slot("toast")
        .aria(AriaProps::new().role(AriaRole::Status).live(AriaLive::Polite))
        .class(resolved.root)
        .child(children)
}
"#;
