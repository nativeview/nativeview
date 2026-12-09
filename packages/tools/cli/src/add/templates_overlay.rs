//! Built-in copy-in Rust component recipe templates: `checkbox`, `dialog`, `tabs`, `select`.

/// Copy-in template for `checkbox.rs`.
pub(crate) const CHECKBOX_TEMPLATE: &str = r#"//! Copy-in Checkbox recipe and thin wrapper over `nativeview_ui::Checkbox`.

use nativeview_reactive::Callback;
use nativeview_style::{recipe, tw, StyleSpec};
use nativeview_ui::CheckboxState;
use nativeview_view::{component, OptTextProp, Prop, View};

recipe! {
    /// Multi-part slot recipe for [`UiCheckbox`].
    pub struct CheckboxRecipe {
        slots: { root },
        base: {
            root: "inline-flex flex-row items-center gap-2 rounded-sm focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50",
        },
        variants: {
            size: {
                Sm => { root: "py-0.5 text-xs" },
                Md => { root: "py-1 text-sm" },
                Lg => { root: "py-1.5 text-base" },
            },
            invalid: bool {
                true => { root: "text-destructive" },
            },
        },
        default_variants: {
            size: Md,
            invalid: false,
        },
    }
}

/// Thin recipe-styled checkbox wrapper delegating tri-state ARIA and keyboard handling to
/// `nativeview_ui::Checkbox`.
#[component]
pub fn UiCheckbox(
    #[prop(default)] checked: Prop<CheckboxState>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] size: CheckboxRecipeSize,
    #[prop(default = false)] invalid: bool,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<bool>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    #[prop(default)] slots: CheckboxRecipeSlots,
) -> impl View {
    let props = CheckboxRecipeProps::default()
        .size(size)
        .invalid(invalid);
    let overrides = CheckboxRecipeSlots {
        root: slots.root.merge(class).merge(tw!("cursor-pointer")),
    };
    let resolved = CheckboxRecipe.resolve_specs(&props, &overrides);

    let mut checkbox = nativeview_ui::Checkbox::builder()
        .checked(checked)
        .disabled(disabled)
        .label(label)
        .accessibility_label(accessibility_label)
        .test_id(test_id)
        .class(resolved.root);
    if let Some(cb) = on_change {
        checkbox = checkbox.on_change(cb);
    }
    checkbox.build()
}
"#;

/// Copy-in template for `dialog.rs`.
pub(crate) const DIALOG_TEMPLATE: &str = r#"//! Copy-in Dialog recipe and thin wrapper over `nativeview_ui::Dialog`.

use nativeview_reactive::Callback;
use nativeview_style::{recipe, tw, StyleSpec};
use nativeview_view::{component, ChildrenFn, Node, OptTextProp, Prop, View};

recipe! {
    /// Multi-part slot recipe for [`UiDialog`].
    pub struct DialogRecipe {
        slots: { surface, body },
        base: {
            surface: "flex flex-col gap-4 rounded-xl bg-popover text-popover-foreground border border-border shadow-xl p-6",
            body: "flex flex-col gap-3 min-w-0",
        },
        variants: {
            size: {
                Sm => { surface: "max-w-[380px]" },
                Md => { surface: "max-w-[520px]" },
                Lg => { surface: "max-w-[680px]" },
            },
        },
        default_variants: {
            size: Md,
        },
    }
}

/// Thin recipe-styled modal dialog wrapper delegating top-layer overlay, focus trap, and Escape
/// dismissal to `nativeview_ui::Dialog`.
#[component]
pub fn UiDialog(
    open: Prop<bool>,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] description: OptTextProp,
    #[prop(default)] size: DialogRecipeSize,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_close: Option<Callback<()>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    #[prop(default)] slots: DialogRecipeSlots,
    children: ChildrenFn,
) -> impl View {
    let props = DialogRecipeProps::default().size(size);
    let overrides = DialogRecipeSlots {
        surface: slots.surface.merge(class).merge(tw!("w-full")),
        body: slots.body,
    };
    let resolved = DialogRecipe.resolve_specs(&props, &overrides);
    let body_spec = resolved.body;

    let mut dialog = nativeview_ui::Dialog::builder()
        .open(open)
        .title(title)
        .description(description)
        .test_id(test_id)
        .class(resolved.surface)
        .children(ChildrenFn::new(move || {
            Node::new()
                .data_slot("dialog-body")
                .class(body_spec.clone())
                .child(children.call())
        }));
    if let Some(cb) = on_open_change {
        dialog = dialog.on_open_change(cb);
    }
    if let Some(cb) = on_close {
        dialog = dialog.on_close(cb);
    }
    dialog.build()
}
"#;

/// Copy-in template for `tabs.rs`.
pub(crate) const TABS_TEMPLATE: &str = r#"//! Copy-in Tabs recipe and thin wrappers over `nativeview_ui::{TabsRoot, TabList, TabTrigger, TabPanel}`.

use nativeview_reactive::Callback;
use nativeview_style::{recipe, tw, StyleSpec};
use nativeview_view::{component, AnyView, ChildrenFn, OptTextProp, Prop, View};

recipe! {
    /// Multi-part slot recipe for tabbed interfaces.
    pub struct TabsRecipe {
        slots: { root, list, trigger, panel },
        base: {
            root: "flex flex-col gap-3 w-full",
            list: "inline-flex flex-row items-center gap-1 rounded-lg bg-muted p-1",
            trigger: "inline-flex flex-row items-center justify-center rounded-md px-3 py-1.5 text-sm font-medium text-muted-foreground hover:text-foreground selected:bg-background selected:text-foreground selected:shadow-xs focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50",
            panel: "flex flex-col gap-2 rounded-lg p-1 min-w-0",
        },
        variants: {
            size: {
                Sm => { trigger: "px-2.5 py-1 text-xs" },
                Md => { trigger: "px-3 py-1.5 text-sm" },
                Lg => { trigger: "px-4 py-2 text-base" },
            },
        },
        default_variants: {
            size: Md,
        },
    }
}

/// Thin recipe-styled wrapper over `nativeview_ui::TabsRoot`.
#[component]
pub fn UiTabs(
    #[prop(default)] value: OptTextProp,
    #[prop(default, into)] default_value: String,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let resolved = TabsRecipe.resolve_specs(
        &TabsRecipeProps::default(),
        &TabsRecipeSlots::default().root(class.merge(tw!("min-w-0"))),
    );

    let mut tabs = nativeview_ui::TabsRoot::builder()
        .value(value)
        .default_value(default_value)
        .test_id(test_id)
        .class(resolved.root)
        .children(children);
    if let Some(cb) = on_change {
        tabs = tabs.on_change(cb);
    }
    tabs.build()
}

/// Thin recipe-styled wrapper over `nativeview_ui::TabList`.
#[component]
pub fn UiTabList(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let resolved = TabsRecipe.resolve_specs(
        &TabsRecipeProps::default(),
        &TabsRecipeSlots::default().list(class),
    );

    nativeview_ui::TabList::builder()
        .accessibility_label(accessibility_label)
        .test_id(test_id)
        .class(resolved.list)
        .children(children)
        .build()
}

/// Thin recipe-styled wrapper over `nativeview_ui::TabTrigger`.
#[component]
pub fn UiTabTrigger(
    #[prop(into)] value: String,
    #[prop(default)] size: TabsRecipeSize,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let resolved = TabsRecipe.resolve_specs(
        &TabsRecipeProps::default().size(size),
        &TabsRecipeSlots::default().trigger(class),
    );

    nativeview_ui::TabTrigger::builder()
        .value(value)
        .disabled(disabled)
        .test_id(test_id)
        .class(resolved.trigger)
        .children(children)
        .build()
}

/// Thin recipe-styled wrapper over `nativeview_ui::TabPanel`.
#[component]
pub fn UiTabPanel(
    #[prop(into)] value: String,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    children: ChildrenFn,
) -> impl View {
    let resolved = TabsRecipe.resolve_specs(
        &TabsRecipeProps::default(),
        &TabsRecipeSlots::default().panel(class),
    );

    nativeview_ui::TabPanel::builder()
        .value(value)
        .test_id(test_id)
        .class(resolved.panel)
        .children(children)
        .build()
}
"#;

/// Copy-in template for `select.rs`.
pub(crate) const SELECT_TEMPLATE: &str = r#"//! Copy-in Select recipe and thin wrapper over `nativeview_ui::Select`.

use nativeview_reactive::Callback;
use nativeview_style::{recipe, tw, StyleSpec};
use nativeview_ui::ListOption;
use nativeview_view::{
    component, use_style_env, use_theme_values, Node, OptProp, OptTextProp, Prop, TextProp, View,
};

recipe! {
    /// Multi-part slot recipe for [`UiSelect`].
    pub struct SelectRecipe {
        slots: { root, trigger },
        base: {
            root: "flex flex-col gap-1.5 w-full",
            trigger: "w-full rounded-md border border-input bg-background text-foreground focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50",
        },
        variants: {
            size: {
                Sm => { trigger: "min-h-8 px-2.5 py-1 text-xs" },
                Md => { trigger: "min-h-9 px-3 py-1.5 text-sm" },
                Lg => { trigger: "min-h-11 px-3.5 py-2 text-base" },
            },
            invalid: bool {
                true => { trigger: "border-destructive focus-visible:ring-destructive" },
            },
        },
        default_variants: {
            size: Md,
            invalid: false,
        },
    }
}

/// Thin recipe-styled select wrapper delegating popup positioning, keyboard navigation, and
/// typeahead selection to `nativeview_ui::Select`.
#[component]
pub fn UiSelect(
    options: Prop<Vec<ListOption>>,
    #[prop(default)] value: OptTextProp,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(default)] label: OptTextProp,
    #[prop(default = "Select an option")] placeholder: TextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(default)] size: SelectRecipeSize,
    #[prop(default = false)] invalid: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: StyleSpec,
    #[prop(default)] slots: SelectRecipeSlots,
) -> impl View {
    let props = SelectRecipeProps::default()
        .size(size)
        .invalid(invalid);
    let overrides = SelectRecipeSlots {
        root: slots.root.merge(class).merge(tw!("min-w-0")),
        trigger: slots.trigger,
    };
    let resolved = SelectRecipe.resolve_specs(&props, &overrides);
    let trigger_spec = resolved.trigger;

    let trigger_style = OptProp::Derived(Box::new(move || {
        let theme = use_theme_values();
        let env = use_style_env();
        Some(trigger_spec.resolve(&theme, &env))
    }));

    let mut select = nativeview_ui::Select::builder()
        .options(options)
        .value(value)
        .label(label)
        .placeholder(placeholder)
        .helper_text(helper_text)
        .error(error)
        .disabled(disabled)
        .test_id(test_id)
        .nv_style(trigger_style);
    if let Some(cb) = on_change {
        select = select.on_change(cb);
    }

    Node::new()
        .data_slot("select-root")
        .class(resolved.root)
        .child(select.build())
}
"#;
