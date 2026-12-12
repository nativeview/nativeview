//! Built-in copy-in Rust component templates: interactive & navigation controls (`radio_group`,
//! `slider`, `collapsible`, `accordion`, `tabs`, `navbar`, `toolbar`) over `nativeview_primitives`.

pub(crate) const RADIO_GROUP_TEMPLATE: &str = r#"//! Copy-in RadioGroup over `nativeview_primitives::radio_group`.

use nativeview_primitives::radio_group;
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, Node, OptProp, Prop, View};

#[component]
pub fn RadioGroup(
    #[prop(default)] value: OptProp<String>,
    #[prop(default)] default_value: String,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let mut b = radio_group::Root::builder()
        .value(value)
        .default_value(default_value)
        .class(tw!("flex-col gap-2").merge(class))
        .children(children);
    if let Some(cb) = on_value_change {
        b = b.on_value_change(cb);
    }
    b.build()
}

#[component]
pub fn RadioGroupItem(
    #[prop(into)] value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] class: StyleSpec,
) -> impl View {
    radio_group::Item::builder()
        .value(value)
        .disabled(disabled)
        .class(tw!("inline-flex h-4 w-4 items-center justify-center rounded-full border border-primary focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50").merge(class))
        .children(AnyView::new(
            radio_group::Indicator::builder()
                .children(ChildrenFn::new(|| AnyView::new(Node::new().class(tw!("h-2 w-2 rounded-full bg-primary")))))
                .build(),
        ))
        .build()
}
"#;

pub(crate) const SLIDER_TEMPLATE: &str = r#"//! Copy-in Slider over `nativeview_primitives::slider`.

use nativeview_primitives::slider;
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, OptProp, Prop, View};

#[component]
pub fn Slider(
    #[prop(default)] value: OptProp<f64>,
    #[prop(default = 50.0)] default_value: f64,
    #[prop(default = 0.0)] min: f64,
    #[prop(default = 100.0)] max: f64,
    #[prop(default = 1.0)] step: f64,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<f64>>,
    #[prop(default)] class: StyleSpec,
) -> impl View {
    let mut b = slider::Root::builder()
        .value(value)
        .default_value(default_value)
        .min(min)
        .max(max)
        .step(step)
        .disabled(disabled)
        .class(tw!("relative flex-row w-full items-center py-2").merge(class))
        .children(AnyView::new(
            slider::Track::builder()
                .class(tw!("relative h-2 w-full grow overflow-hidden rounded-full bg-secondary"))
                .children(AnyView::new(
                    slider::Range::builder().class(tw!("h-full bg-primary")).build(),
                ))
                .build(),
        ));
    if let Some(cb) = on_value_change {
        b = b.on_value_change(cb);
    }
    b.build()
}
"#;

pub(crate) const COLLAPSIBLE_TEMPLATE: &str = r#"//! Copy-in Collapsible over `nativeview_primitives::collapsible`.

use nativeview_primitives::collapsible;
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, OptProp, View};

#[component]
pub fn Collapsible(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let mut b = collapsible::Root::builder()
        .open(open)
        .default_open(default_open)
        .class(tw!("flex-col gap-2").merge(class))
        .children(children);
    if let Some(cb) = on_open_change {
        b = b.on_open_change(cb);
    }
    b.build()
}

#[component]
pub fn CollapsibleTrigger(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    collapsible::Trigger::builder()
        .class(tw!("flex-row items-center justify-between rounded-md px-3 py-2 text-sm font-medium hover:bg-accent").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn CollapsibleContent(#[prop(default)] class: StyleSpec, children: ChildrenFn) -> impl View {
    collapsible::Content::builder()
        .class(tw!("px-3 pb-2 text-sm text-muted-foreground").merge(class))
        .children(children)
        .build()
}
"#;

pub(crate) const ACCORDION_TEMPLATE: &str = r#"//! Copy-in Accordion over `nativeview_primitives::accordion`.

use nativeview_primitives::accordion::{self, AccordionType};
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, View};

#[component]
pub fn Accordion(
    #[prop(default)] kind: AccordionType,
    #[prop(default = true)] collapsible: bool,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    accordion::Root::builder()
        .kind(kind)
        .collapsible(collapsible)
        .class(tw!("flex-col w-full").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn AccordionItem(#[prop(into)] value: String, #[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    accordion::Item::builder()
        .value(value)
        .class(tw!("flex-col border border-border rounded-md px-3").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn AccordionTrigger(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    accordion::Trigger::builder()
        .class(tw!("flex-row flex-1 items-center justify-between py-4 text-sm font-medium hover:text-primary").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn AccordionContent(#[prop(default)] class: StyleSpec, children: ChildrenFn) -> impl View {
    accordion::Content::builder()
        .class(tw!("pb-4 text-sm text-muted-foreground").merge(class))
        .children(children)
        .build()
}
"#;

pub(crate) const TABS_TEMPLATE: &str = r#"//! Copy-in Tabs over `nativeview_primitives::tabs`.

use nativeview_primitives::tabs;
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, OptProp, View};

#[component]
pub fn Tabs(
    #[prop(default)] value: OptProp<String>,
    #[prop(default)] default_value: String,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let mut b = tabs::Root::builder()
        .value(value)
        .default_value(default_value)
        .class(tw!("flex-col gap-3").merge(class))
        .children(children);
    if let Some(cb) = on_value_change {
        b = b.on_value_change(cb);
    }
    b.build()
}

#[component]
pub fn TabsList(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    tabs::List::builder()
        .class(tw!("inline-flex flex-row items-center rounded-md bg-muted p-1 text-muted-foreground").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn TabsTrigger(#[prop(into)] value: String, #[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    tabs::Trigger::builder()
        .value(value)
        .class(tw!("inline-flex items-center justify-center rounded-sm px-3 py-1.5 text-sm font-medium selected:bg-background selected:text-foreground selected:shadow-xs").merge(class))
        .children(children)
        .build()
}

#[component]
pub fn TabsContent(#[prop(into)] value: String, #[prop(default)] class: StyleSpec, children: ChildrenFn) -> impl View {
    tabs::Panel::builder()
        .value(value)
        .class(tw!("mt-2").merge(class))
        .children(children)
        .build()
}
"#;

pub(crate) const NAVBAR_TEMPLATE: &str = r#"//! Copy-in Navbar component (`Navbar`).

use nativeview_style::{tw, StyleSpec};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{component, AnyView, AriaProps, Node, View};

#[component]
pub fn Navbar(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    Node::new()
        .data_slot("navbar")
        .aria(AriaProps::new().role(AriaRole::Navigation))
        .class(tw!("flex-row w-full items-center justify-between gap-4 border border-border bg-background px-6 py-3").merge(class))
        .child(children)
}
"#;

pub(crate) const TOOLBAR_TEMPLATE: &str = r#"//! Copy-in Toolbar component (`Toolbar`).

use nativeview_style::{tw, StyleSpec};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{component, AnyView, AriaProps, Node, View};

#[component]
pub fn Toolbar(#[prop(default)] class: StyleSpec, children: AnyView) -> impl View {
    Node::new()
        .data_slot("toolbar")
        .aria(AriaProps::new().role(AriaRole::Toolbar))
        .class(tw!("inline-flex flex-row items-center gap-1 rounded-md border border-border bg-surface p-1").merge(class))
        .child(children)
}
"#;
