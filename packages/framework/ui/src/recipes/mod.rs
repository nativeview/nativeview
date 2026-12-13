//! Curated [`StylePreset`] design-system presets, compile-time multi-part `recipe!` definitions
//! for core controls, and swappable [`RecipeTheme`] subtree context.

mod controls;
mod data;
mod forms;
mod navigation;
#[cfg(feature = "overlays")]
mod overlays;

use std::fmt;
use std::sync::{Arc, LazyLock};

use nativeview_reactive::{create_effect, provide_context, try_use_context, untrack, LocalSignal};
use nativeview_style::{tw, SlotRecipe, StyleSpec};
use nativeview_view::{component, AnyView, Prop, View};

#[cfg(feature = "button")]
pub use controls::{
    ButtonRecipe, ButtonRecipeProps, ButtonRecipeResolved, ButtonRecipeSlots, ButtonSlots,
};
pub use controls::{
    BadgeRecipe, BadgeRecipeProps, BadgeRecipeResolved, BadgeRecipeSlots, BadgeSlots,
    CardRecipe, CardRecipeProps, CardRecipeResolved, CardRecipeSlots, CardSlots, CheckboxRecipe,
    CheckboxRecipeProps, CheckboxRecipeResolved, CheckboxRecipeSlots, CheckboxSlots, DialogRecipe,
    DialogRecipeProps, DialogRecipeResolved, DialogRecipeSlots, DialogSlots, InputRecipe,
    InputRecipeProps, InputRecipeResolved, InputRecipeSlots, InputSlots, SwitchRecipe,
    SwitchRecipeProps, SwitchRecipeResolved, SwitchRecipeSlots, SwitchSlots, TabsRecipe,
    TabsRecipeProps, TabsRecipeResolved, TabsRecipeSlots, TabsSlots,
};
pub use data::{
    AccordionRecipe, AccordionRecipeProps, AccordionRecipeResolved, AccordionRecipeSlots,
    AccordionSlots, CollapsibleRecipe, CollapsibleRecipeProps, CollapsibleRecipeResolved,
    CollapsibleRecipeSlots, CollapsibleSlots, DatePickerRecipe, DatePickerRecipeProps,
    DatePickerRecipeResolved, DatePickerRecipeSlots, DatePickerSlots, SeparatorRecipe,
    SeparatorRecipeProps, SeparatorRecipeResolved, SeparatorRecipeSlots, SeparatorSlots,
    TableRecipe, TableRecipeProps, TableRecipeResolved, TableRecipeSlots, TableSlots,
};
pub use forms::{
    GaugeRecipe, GaugeRecipeProps, GaugeRecipeResolved, GaugeRecipeSlots, GaugeSlots,
    ProgressRecipe, ProgressRecipeProps, ProgressRecipeResolved, ProgressRecipeSlots,
    ProgressSlots, RadioGroupRecipe, RadioGroupRecipeProps, RadioGroupRecipeResolved,
    RadioGroupRecipeSlots, RadioGroupSlots, SliderRecipe, SliderRecipeProps, SliderRecipeResolved,
    SliderRecipeSlots, SliderSlots,
};
pub use navigation::{
    AppShellRecipe, AppShellRecipeProps, AppShellRecipeResolved, AppShellRecipeSlots,
    AppShellSlots, NavbarRecipe, NavbarRecipeProps, NavbarRecipeResolved, NavbarRecipeSlots,
    NavbarSlots, ToolbarRecipe, ToolbarRecipeProps, ToolbarRecipeResolved, ToolbarRecipeSlots,
    ToolbarSlots,
};
#[cfg(feature = "overlays")]
pub use overlays::{
    BottomSheetRecipe, BottomSheetRecipeProps, BottomSheetRecipeResolved, BottomSheetRecipeSlots,
    BottomSheetSlots, ComboboxRecipe, ComboboxRecipeProps, ComboboxRecipeResolved,
    ComboboxRecipeSlots, ComboboxSlots, ContextMenuRecipe, ContextMenuRecipeProps,
    ContextMenuRecipeResolved, ContextMenuRecipeSlots, ContextMenuSlots, DropdownMenuRecipe,
    DropdownMenuRecipeProps, DropdownMenuRecipeResolved, DropdownMenuRecipeSlots,
    DropdownMenuSlots, HoverCardRecipe, HoverCardRecipeProps, HoverCardRecipeResolved,
    HoverCardRecipeSlots, HoverCardSlots, PopoverRecipe, PopoverRecipeProps, PopoverRecipeResolved,
    PopoverRecipeSlots, PopoverSlots, SelectRecipe, SelectRecipeProps, SelectRecipeResolved,
    SelectRecipeSlots, SelectSlots, SheetRecipe, SheetRecipeProps, SheetRecipeResolved,
    SheetRecipeSlots, SheetSlots, ToastRecipe, ToastRecipeProps, ToastRecipeResolved,
    ToastRecipeSlots, ToastSlots, TooltipRecipe, TooltipRecipeProps, TooltipRecipeResolved,
    TooltipRecipeSlots, TooltipSlots,
};
pub use crate::theme::style_presets::StylePreset;
use crate::theme::PlatformLook;

/// Shared resolver function type for one component's multi-part slot recipe.
pub type RecipeResolver<P, S> = Arc<dyn Fn(&P) -> S + Send + Sync>;

/// Generates `.with_<name>_recipe(...)` and `.extend_<name>(...)` builders on [`RecipeTheme`].
macro_rules! impl_recipe_theme_builders {
    ($(
        $(#[$meta:meta])*
        $field:ident => ($with_fn:ident, $extend_fn:ident, $props:ty, $slots:ty, $doc_target:literal)
    ),* $(,)?) => {
        impl RecipeTheme {
            $(
                $(#[$meta])*
                #[doc = concat!("Replaces the ", $doc_target, " recipe with any [`SlotRecipe`] matching [`", stringify!($props), "`].")]
                pub fn $with_fn<R>(mut self, recipe: R) -> Self
                where
                    R: SlotRecipe<Variants = $props, Slots = $slots> + Send + Sync + 'static,
                {
                    self.$field = Arc::new(move |props| recipe.resolve_slots(props));
                    self
                }

                $(#[$meta])*
                #[doc = concat!("Layers a customization closure on top of the current ", $doc_target, " recipe.")]
                pub fn $extend_fn(
                    mut self,
                    f: impl Fn(&$props, &mut $slots) + Send + Sync + 'static,
                ) -> Self {
                    let prev = self.$field;
                    self.$field = Arc::new(move |props| {
                        let mut slots = prev(props);
                        f(props, &mut slots);
                        slots
                    });
                    self
                }
            )*
        }
    };
}

/// Swappable registry of core component slot recipes provided via [`RecipeThemeProvider`].
///
/// Cloning is O(1) (`Arc::clone` per component resolver). Apps can swap any single control's
/// recipe via `.with_*_recipe(...)`, layer adjustments with `.extend_*(...)`, or select an entire
/// preset language with [`Self::for_preset`].
#[derive(Clone)]
pub struct RecipeTheme {
    /// Resolver for [`crate::Button`] slots.
    #[cfg(feature = "button")]
    pub button: RecipeResolver<ButtonRecipeProps, ButtonRecipeSlots>,
    /// Resolver for [`crate::Badge`] slots.
    pub badge: RecipeResolver<BadgeRecipeProps, BadgeRecipeSlots>,
    /// Resolver for [`crate::Card`] slots.
    pub card: RecipeResolver<CardRecipeProps, CardRecipeSlots>,
    /// Resolver for [`crate::Input`] slots.
    pub input: RecipeResolver<InputRecipeProps, InputRecipeSlots>,
    /// Resolver for [`crate::Dialog`] slots.
    pub dialog: RecipeResolver<DialogRecipeProps, DialogRecipeSlots>,
    /// Resolver for [`crate::TabsRoot`] / [`crate::TabList`] / [`crate::TabTrigger`] / [`crate::TabPanel`] slots.
    pub tabs: RecipeResolver<TabsRecipeProps, TabsRecipeSlots>,
    /// Resolver for [`crate::Switch`] slots.
    pub switch: RecipeResolver<SwitchRecipeProps, SwitchRecipeSlots>,
    /// Resolver for [`crate::Checkbox`] slots.
    pub checkbox: RecipeResolver<CheckboxRecipeProps, CheckboxRecipeSlots>,
    /// Resolver for [`crate::Slider`] and [`crate::RangeSlider`] slots.
    pub slider: RecipeResolver<SliderRecipeProps, SliderRecipeSlots>,
    /// Resolver for [`crate::RadioGroup`] slots.
    pub radio_group: RecipeResolver<RadioGroupRecipeProps, RadioGroupRecipeSlots>,
    /// Resolver for [`crate::Progress`] slots.
    pub progress: RecipeResolver<ProgressRecipeProps, ProgressRecipeSlots>,
    /// Resolver for [`crate::Gauge`] slots.
    pub gauge: RecipeResolver<GaugeRecipeProps, GaugeRecipeSlots>,
    /// Resolver for [`crate::Accordion`] and [`crate::Disclosure`] slots.
    pub accordion: RecipeResolver<AccordionRecipeProps, AccordionRecipeSlots>,
    /// Resolver for [`crate::Collapsible`] slots.
    pub collapsible: RecipeResolver<CollapsibleRecipeProps, CollapsibleRecipeSlots>,
    /// Resolver for [`crate::Table`] compound slots.
    pub table: RecipeResolver<TableRecipeProps, TableRecipeSlots>,
    /// Resolver for [`crate::DatePicker`] and [`crate::DateRangePicker`] slots.
    pub date_picker: RecipeResolver<DatePickerRecipeProps, DatePickerRecipeSlots>,
    /// Resolver for [`crate::Separator`] slots.
    pub separator: RecipeResolver<SeparatorRecipeProps, SeparatorRecipeSlots>,
    /// Resolver for [`crate::Navbar`] slots.
    pub navbar: RecipeResolver<NavbarRecipeProps, NavbarRecipeSlots>,
    /// Resolver for [`crate::Toolbar`] and [`crate::ToolbarGroup`] slots.
    pub toolbar: RecipeResolver<ToolbarRecipeProps, ToolbarRecipeSlots>,
    /// Resolver for [`crate::AppShell`] slots.
    pub app_shell: RecipeResolver<AppShellRecipeProps, AppShellRecipeSlots>,
    /// Resolver for [`crate::Select`] slots.
    #[cfg(feature = "overlays")]
    pub select: RecipeResolver<SelectRecipeProps, SelectRecipeSlots>,
    /// Resolver for [`crate::Combobox`] slots.
    #[cfg(feature = "overlays")]
    pub combobox: RecipeResolver<ComboboxRecipeProps, ComboboxRecipeSlots>,
    /// Resolver for [`crate::Sheet`] slots.
    #[cfg(feature = "overlays")]
    pub sheet: RecipeResolver<SheetRecipeProps, SheetRecipeSlots>,
    /// Resolver for [`crate::BottomSheet`] slots.
    #[cfg(feature = "overlays")]
    pub bottom_sheet: RecipeResolver<BottomSheetRecipeProps, BottomSheetRecipeSlots>,
    /// Resolver for [`crate::Popover`] slots.
    #[cfg(feature = "overlays")]
    pub popover: RecipeResolver<PopoverRecipeProps, PopoverRecipeSlots>,
    /// Resolver for [`crate::DropdownMenu`] slots.
    #[cfg(feature = "overlays")]
    pub dropdown_menu: RecipeResolver<DropdownMenuRecipeProps, DropdownMenuRecipeSlots>,
    /// Resolver for [`crate::ContextMenu`] slots.
    #[cfg(feature = "overlays")]
    pub context_menu: RecipeResolver<ContextMenuRecipeProps, ContextMenuRecipeSlots>,
    /// Resolver for [`crate::HoverCard`] slots.
    #[cfg(feature = "overlays")]
    pub hover_card: RecipeResolver<HoverCardRecipeProps, HoverCardRecipeSlots>,
    /// Resolver for [`crate::Tooltip`] slots.
    #[cfg(feature = "overlays")]
    pub tooltip: RecipeResolver<TooltipRecipeProps, TooltipRecipeSlots>,
    /// Resolver for [`crate::ToastViewport`] / toast item slots.
    #[cfg(feature = "overlays")]
    pub toast: RecipeResolver<ToastRecipeProps, ToastRecipeSlots>,
}

impl fmt::Debug for RecipeTheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecipeTheme").finish_non_exhaustive()
    }
}

static DEFAULT_RECIPE_THEME: LazyLock<RecipeTheme> = LazyLock::new(|| RecipeTheme {
    #[cfg(feature = "button")]
    button: Arc::new(|props| ButtonRecipe.resolve_slots(props)),
    badge: Arc::new(|props| BadgeRecipe.resolve_slots(props)),
    card: Arc::new(|props| CardRecipe.resolve_slots(props)),
    input: Arc::new(|props| InputRecipe.resolve_slots(props)),
    dialog: Arc::new(|props| DialogRecipe.resolve_slots(props)),
    tabs: Arc::new(|props| TabsRecipe.resolve_slots(props)),
    switch: Arc::new(|props| SwitchRecipe.resolve_slots(props)),
    checkbox: Arc::new(|props| CheckboxRecipe.resolve_slots(props)),
    slider: Arc::new(|props| SliderRecipe.resolve_slots(props)),
    radio_group: Arc::new(|props| RadioGroupRecipe.resolve_slots(props)),
    progress: Arc::new(|props| ProgressRecipe.resolve_slots(props)),
    gauge: Arc::new(|props| GaugeRecipe.resolve_slots(props)),
    accordion: Arc::new(|props| AccordionRecipe.resolve_slots(props)),
    collapsible: Arc::new(|props| CollapsibleRecipe.resolve_slots(props)),
    table: Arc::new(|props| TableRecipe.resolve_slots(props)),
    date_picker: Arc::new(|props| DatePickerRecipe.resolve_slots(props)),
    separator: Arc::new(|props| SeparatorRecipe.resolve_slots(props)),
    navbar: Arc::new(|props| NavbarRecipe.resolve_slots(props)),
    toolbar: Arc::new(|props| ToolbarRecipe.resolve_slots(props)),
    app_shell: Arc::new(|props| AppShellRecipe.resolve_slots(props)),
    #[cfg(feature = "overlays")]
    select: Arc::new(|props| SelectRecipe.resolve_slots(props)),
    #[cfg(feature = "overlays")]
    combobox: Arc::new(|props| ComboboxRecipe.resolve_slots(props)),
    #[cfg(feature = "overlays")]
    sheet: Arc::new(|props| SheetRecipe.resolve_slots(props)),
    #[cfg(feature = "overlays")]
    bottom_sheet: Arc::new(|props| BottomSheetRecipe.resolve_slots(props)),
    #[cfg(feature = "overlays")]
    popover: Arc::new(|props| PopoverRecipe.resolve_slots(props)),
    #[cfg(feature = "overlays")]
    dropdown_menu: Arc::new(|props| DropdownMenuRecipe.resolve_slots(props)),
    #[cfg(feature = "overlays")]
    context_menu: Arc::new(|props| ContextMenuRecipe.resolve_slots(props)),
    #[cfg(feature = "overlays")]
    hover_card: Arc::new(|props| HoverCardRecipe.resolve_slots(props)),
    #[cfg(feature = "overlays")]
    tooltip: Arc::new(|props| TooltipRecipe.resolve_slots(props)),
    #[cfg(feature = "overlays")]
    toast: Arc::new(|props| ToastRecipe.resolve_slots(props)),
});

static TERMINAL_RECIPE_THEME: LazyLock<RecipeTheme> = LazyLock::new(build_terminal_recipe_theme);

fn build_terminal_recipe_theme() -> RecipeTheme {
    let theme = RecipeTheme::default()
        .extend_badge(|_, slots| {
            slots.root = core::mem::take(&mut slots.root)
                .merge(tw!("py-0 border-0 rounded-none px-1"));
        })
        .extend_input(|props, slots| {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
            slots.field = core::mem::take(&mut slots.field).merge(tw!(
                "min-h-0 py-0 px-2 border hc:border rounded-none leading-none \
                 focus:ring-1 focus:-outline-offset-1 focus-visible:ring-1 focus-visible:-outline-offset-1"
            ));
            if props.multiline {
                slots.field = core::mem::take(&mut slots.field).merge(tw!("min-h-12"));
            }
        });
    #[cfg(feature = "overlays")]
    let theme = theme
        .extend_select(|props, slots| {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
            slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!(
                "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none \
                 focus-visible:ring-1 focus-visible:-outline-offset-1 focus-visible:bg-accent"
            ));
            slots.value = core::mem::take(&mut slots.value).merge(tw!("leading-none"));
            slots.option_label = core::mem::take(&mut slots.option_label).merge(tw!("leading-none"));
            if props.open {
                slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!("bg-accent"));
            }
            // `border` (1pt) + `px-[7px] py-[15px]` aligns the interior exactly to 1 column × 1 row
            // inside the 8×16 terminal box border with zero wasted blank rows or clipped options.
            slots.popover = core::mem::take(&mut slots.popover).merge(tw!(
                "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none"
            ));
            slots.option = core::mem::take(&mut slots.option).merge(tw!(
                "min-h-0 py-0 px-2 border-0 rounded-none leading-none"
            ));
            if props.highlighted {
                slots.option = core::mem::take(&mut slots.option).merge(tw!("bg-accent border-0"));
                slots.option_label = core::mem::take(&mut slots.option_label)
                    .merge(tw!("text-accent-foreground"));
                slots.indicator = core::mem::take(&mut slots.indicator)
                    .merge(tw!("text-accent-foreground"));
            }
        })
        .extend_combobox(|props, slots| {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
            slots.input = core::mem::take(&mut slots.input).merge(tw!(
                "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none \
                 focus:ring-1 focus:-outline-offset-1 focus-visible:ring-1 focus-visible:-outline-offset-1"
            ));
            slots.popover = core::mem::take(&mut slots.popover).merge(tw!(
                "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none"
            ));
            slots.option = core::mem::take(&mut slots.option).merge(tw!(
                "min-h-0 py-0 px-2 border-0 rounded-none leading-none"
            ));
            slots.empty = core::mem::take(&mut slots.empty).merge(tw!("py-0 px-2"));
            if props.highlighted {
                slots.option = core::mem::take(&mut slots.option).merge(tw!("bg-accent border-0"));
                slots.option_label = core::mem::take(&mut slots.option_label)
                    .merge(tw!("text-accent-foreground"));
            }
        })
        .extend_dropdown_menu(|props, slots| {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
            slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!(
                "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none \
                 focus-visible:ring-1 focus-visible:-outline-offset-1 focus-visible:bg-accent"
            ));
            if props.open {
                slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!("bg-accent"));
            }
            slots.content = core::mem::take(&mut slots.content).merge(tw!(
                "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none"
            ));
            slots.item = core::mem::take(&mut slots.item).merge(tw!(
                "min-h-0 py-0 px-2 border-0 rounded-none leading-none \
                 focus-visible:ring-1 focus-visible:-outline-offset-1 focus-visible:bg-accent"
            ));
            if props.active {
                slots.item = core::mem::take(&mut slots.item).merge(tw!("bg-accent border-0"));
                if !props.destructive {
                    slots.item_label = core::mem::take(&mut slots.item_label)
                        .merge(tw!("text-accent-foreground"));
                }
            }
        })
        .extend_context_menu(|props, slots| {
            slots.content = core::mem::take(&mut slots.content).merge(tw!(
                "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none"
            ));
            slots.item = core::mem::take(&mut slots.item).merge(tw!(
                "min-h-0 py-0 px-2 border-0 rounded-none leading-none \
                 focus-visible:ring-1 focus-visible:-outline-offset-1 focus-visible:bg-accent"
            ));
            if props.active {
                slots.item = core::mem::take(&mut slots.item).merge(tw!("bg-accent border-0"));
                if !props.destructive {
                    slots.item_label = core::mem::take(&mut slots.item_label)
                        .merge(tw!("text-accent-foreground"));
                }
            }
        });
    theme
}

impl Default for RecipeTheme {
    #[inline]
    fn default() -> Self {
        DEFAULT_RECIPE_THEME.clone()
    }
}

impl RecipeTheme {
    /// Creates the default built-in [`RecipeTheme`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a [`RecipeTheme`] tuned for `look`.
    ///
    /// [`PlatformLook::Terminal`] returns cell-aligned single-row badges, triggers, and compact
    /// bordered popovers with solid highlight bars; all other looks return [`Self::default`].
    /// O(1) clone with zero heap allocations after lazy initialization.
    #[inline]
    pub fn for_platform_look(look: PlatformLook) -> Self {
        match look {
            PlatformLook::Terminal => TERMINAL_RECIPE_THEME.clone(),
            PlatformLook::Auto
            | PlatformLook::Apple
            | PlatformLook::Material
            | PlatformLook::Fluent
            | PlatformLook::Adwaita => Self::default(),
        }
    }

    /// Returns a curated [`RecipeTheme`] tuned for `preset` (e.g. pill controls for
    /// [`StylePreset::Soft`], crisp editorial radii for [`StylePreset::Editorial`]).
    pub fn for_preset(preset: StylePreset) -> Self {
        match preset {
            StylePreset::Precision | StylePreset::HighContrast => Self::default(),
            StylePreset::Shadcn => {
                let theme = Self::default().extend_card(|_, slots| {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-lg shadow-xs"));
                });
                #[cfg(feature = "button")]
                let theme = theme.extend_button(|_, slots| {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-md shadow-xs"));
                });
                theme
            }
            StylePreset::Editorial => {
                let theme = Self::default()
                    .extend_card(|_, slots| {
                        slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-sm"));
                    })
                    .extend_badge(|_, slots| {
                        slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-xs"));
                    });
                #[cfg(feature = "button")]
                let theme = theme.extend_button(|_, slots| {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-xs"));
                    slots.label = core::mem::take(&mut slots.label).merge(tw!("tracking-wide"));
                });
                theme
            }
            StylePreset::Soft => {
                let theme = Self::default()
                    .extend_card(|_, slots| {
                        slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-2xl p-5"));
                    })
                    .extend_input(|_, slots| {
                        slots.field = core::mem::take(&mut slots.field).merge(tw!("rounded-xl"));
                    });
                #[cfg(feature = "button")]
                let theme = theme.extend_button(|_, slots| {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-full"));
                });
                #[cfg(feature = "overlays")]
                let theme = theme
                    .extend_select(|_, slots| {
                        slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!("rounded-xl"));
                        slots.popover = core::mem::take(&mut slots.popover).merge(tw!("rounded-xl"));
                    })
                    .extend_popover(|_, slots| {
                        slots.content = core::mem::take(&mut slots.content).merge(tw!("rounded-xl"));
                    });
                theme
            }
        }
    }
}

impl_recipe_theme_builders! {
    #[cfg(feature = "button")]
    button => (with_button_recipe, extend_button, ButtonRecipeProps, ButtonRecipeSlots, "[`crate::Button`]"),
    badge => (with_badge_recipe, extend_badge, BadgeRecipeProps, BadgeRecipeSlots, "[`crate::Badge`]"),
    card => (with_card_recipe, extend_card, CardRecipeProps, CardRecipeSlots, "[`crate::Card`]"),
    input => (with_input_recipe, extend_input, InputRecipeProps, InputRecipeSlots, "[`crate::Input`]"),
    dialog => (with_dialog_recipe, extend_dialog, DialogRecipeProps, DialogRecipeSlots, "[`crate::Dialog`]"),
    tabs => (with_tabs_recipe, extend_tabs, TabsRecipeProps, TabsRecipeSlots, "[`crate::TabsRoot`]"),
    switch => (with_switch_recipe, extend_switch, SwitchRecipeProps, SwitchRecipeSlots, "[`crate::Switch`]"),
    checkbox => (with_checkbox_recipe, extend_checkbox, CheckboxRecipeProps, CheckboxRecipeSlots, "[`crate::Checkbox`]"),
    slider => (with_slider_recipe, extend_slider, SliderRecipeProps, SliderRecipeSlots, "[`crate::Slider`]"),
    radio_group => (with_radio_group_recipe, extend_radio_group, RadioGroupRecipeProps, RadioGroupRecipeSlots, "[`crate::RadioGroup`]"),
    progress => (with_progress_recipe, extend_progress, ProgressRecipeProps, ProgressRecipeSlots, "[`crate::Progress`]"),
    gauge => (with_gauge_recipe, extend_gauge, GaugeRecipeProps, GaugeRecipeSlots, "[`crate::Gauge`]"),
    accordion => (with_accordion_recipe, extend_accordion, AccordionRecipeProps, AccordionRecipeSlots, "[`crate::Accordion`]"),
    collapsible => (with_collapsible_recipe, extend_collapsible, CollapsibleRecipeProps, CollapsibleRecipeSlots, "[`crate::Collapsible`]"),
    table => (with_table_recipe, extend_table, TableRecipeProps, TableRecipeSlots, "[`crate::Table`]"),
    date_picker => (with_date_picker_recipe, extend_date_picker, DatePickerRecipeProps, DatePickerRecipeSlots, "[`crate::DatePicker`]"),
    separator => (with_separator_recipe, extend_separator, SeparatorRecipeProps, SeparatorRecipeSlots, "[`crate::Separator`]"),
    navbar => (with_navbar_recipe, extend_navbar, NavbarRecipeProps, NavbarRecipeSlots, "[`crate::Navbar`]"),
    toolbar => (with_toolbar_recipe, extend_toolbar, ToolbarRecipeProps, ToolbarRecipeSlots, "[`crate::Toolbar`]"),
    app_shell => (with_app_shell_recipe, extend_app_shell, AppShellRecipeProps, AppShellRecipeSlots, "[`crate::AppShell`]"),
    #[cfg(feature = "overlays")]
    select => (with_select_recipe, extend_select, SelectRecipeProps, SelectRecipeSlots, "[`crate::Select`]"),
    #[cfg(feature = "overlays")]
    combobox => (with_combobox_recipe, extend_combobox, ComboboxRecipeProps, ComboboxRecipeSlots, "[`crate::Combobox`]"),
    #[cfg(feature = "overlays")]
    sheet => (with_sheet_recipe, extend_sheet, SheetRecipeProps, SheetRecipeSlots, "[`crate::Sheet`]"),
    #[cfg(feature = "overlays")]
    bottom_sheet => (with_bottom_sheet_recipe, extend_bottom_sheet, BottomSheetRecipeProps, BottomSheetRecipeSlots, "[`crate::BottomSheet`]"),
    #[cfg(feature = "overlays")]
    popover => (with_popover_recipe, extend_popover, PopoverRecipeProps, PopoverRecipeSlots, "[`crate::Popover`]"),
    #[cfg(feature = "overlays")]
    dropdown_menu => (with_dropdown_menu_recipe, extend_dropdown_menu, DropdownMenuRecipeProps, DropdownMenuRecipeSlots, "[`crate::DropdownMenu`]"),
    #[cfg(feature = "overlays")]
    context_menu => (with_context_menu_recipe, extend_context_menu, ContextMenuRecipeProps, ContextMenuRecipeSlots, "[`crate::ContextMenu`]"),
    #[cfg(feature = "overlays")]
    hover_card => (with_hover_card_recipe, extend_hover_card, HoverCardRecipeProps, HoverCardRecipeSlots, "[`crate::HoverCard`]"),
    #[cfg(feature = "overlays")]
    tooltip => (with_tooltip_recipe, extend_tooltip, TooltipRecipeProps, TooltipRecipeSlots, "[`crate::Tooltip`]"),
    #[cfg(feature = "overlays")]
    toast => (with_toast_recipe, extend_toast, ToastRecipeProps, ToastRecipeSlots, "[`crate::ToastViewport`]"),
}

/// Installs a `LocalSignal<T>` in the current reactive scope and keeps it synced when `prop` is
/// reactive. Shared by [`RecipeThemeProvider`] and downstream recipe theme providers.
pub fn provide_reactive_theme_signal<T: Clone + 'static>(prop: Prop<T>) {
    let reactive = prop.is_reactive();
    let initial = untrack(|| prop.get());
    let sig = LocalSignal::new(initial);
    provide_context(sig);
    if reactive {
        create_effect(move || {
            sig.set(prop.get());
        });
    }
}

/// Marker installed by explicit [`RecipeThemeProvider`] scopes so an enclosing or nested
/// [`crate::ThemeProvider`] never clobbers a caller-provided [`RecipeTheme`].
#[derive(Clone, Copy)]
struct ExplicitRecipeTheme;

/// Returns `true` when an explicit [`RecipeThemeProvider`] is mounted in an ancestor scope.
#[inline]
pub(crate) fn has_explicit_recipe_theme() -> bool {
    try_use_context::<ExplicitRecipeTheme>().is_some()
}

/// Provides a swappable [`RecipeTheme`] to its descendant subtree without touching component call
/// sites.
#[component]
pub fn RecipeThemeProvider(
    #[prop(default)] theme: Prop<RecipeTheme>,
    children: AnyView,
) -> impl View {
    provide_context(ExplicitRecipeTheme);
    provide_reactive_theme_signal(theme);
    children
}

/// Reads the nearest enclosing [`RecipeTheme`] (subscribing to updates from
/// [`RecipeThemeProvider`]), falling back to [`RecipeTheme::default`] when no provider is mounted.
pub fn use_recipe_theme() -> RecipeTheme {
    try_use_context::<LocalSignal<RecipeTheme>>()
        .map_or_else(RecipeTheme::default, |sig| sig.get())
}

/// Returns the backing `LocalSignal<RecipeTheme>` of the nearest [`RecipeThemeProvider`], if mounted.
pub fn try_use_recipe_theme() -> Option<LocalSignal<RecipeTheme>> {
    try_use_context::<LocalSignal<RecipeTheme>>()
}

#[cfg(all(test, feature = "button", feature = "text-input"))]
mod tests;

/// Helper merging an optional consumer slot override and optional root `class` on top of a recipe
/// slot [`StyleSpec`] left-to-right via O(1) [`StyleSpec::merge`].
#[inline]
pub fn merge_slot_and_class(
    recipe_slot: StyleSpec,
    slot_override: StyleSpec,
    class_override: StyleSpec,
) -> StyleSpec {
    recipe_slot.merge(slot_override).merge(class_override)
}
