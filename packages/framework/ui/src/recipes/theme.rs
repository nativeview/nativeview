//! Lazy, zero-allocation [`RecipeTheme`] registry.
//!
//! Default, platform-look, and skin themes store only a compact `(skin, terminal)` pair and
//! `overrides: None`, so constructing or cloning a theme performs zero heap allocations and never
//! references any widget's `*Recipe` type. Each widget resolves its own base recipe (plus any
//! look/preset tuning) lazily inside its `resolve_<widget>` or `extend_<widget>` method, letting
//! LLVM LTO dead-code-eliminate every unused widget recipe.

use std::fmt;
use std::sync::Arc;

use nativeview_style::SlotRecipe;

use super::base_resolve::{self, TuneSkinLook};
use super::controls::{
    BadgeRecipeProps, BadgeRecipeSlots, CardRecipeProps, CardRecipeSlots, DialogRecipe,
    DialogRecipeProps, DialogRecipeSlots, InputRecipeProps, InputRecipeSlots, TabsRecipe,
    TabsRecipeProps, TabsRecipeSlots,
};
#[cfg(feature = "button")]
use super::controls::{
    ButtonRecipeProps, ButtonRecipeSlots, IconButtonRecipeProps, IconButtonRecipeSlots,
};
use super::data::{
    AccordionRecipe, AccordionRecipeProps, AccordionRecipeSlots, CollapsibleRecipe,
    CollapsibleRecipeProps, CollapsibleRecipeSlots, DatePickerRecipe, DatePickerRecipeProps,
    DatePickerRecipeSlots, SeparatorRecipe, SeparatorRecipeProps, SeparatorRecipeSlots,
    TableRecipe, TableRecipeProps, TableRecipeSlots,
};
use super::feedback::{
    AlertDialogRecipe, AlertDialogRecipeProps, AlertDialogRecipeSlots, EmptyStateRecipe,
    EmptyStateRecipeProps, EmptyStateRecipeSlots, HoldToConfirmRecipe, HoldToConfirmRecipeProps,
    HoldToConfirmRecipeSlots, SkeletonRecipe, SkeletonRecipeProps, SkeletonRecipeSlots,
    SpinnerRecipe, SpinnerRecipeProps, SpinnerRecipeSlots, ToggleRecipe, ToggleRecipeProps,
    ToggleRecipeSlots,
};
use super::forms::{
    CheckboxRecipe, CheckboxRecipeProps, CheckboxRecipeSlots, GaugeRecipe, GaugeRecipeProps,
    GaugeRecipeSlots, PasswordInputRecipe, PasswordInputRecipeProps, PasswordInputRecipeSlots,
    PinInputRecipe, PinInputRecipeProps, PinInputRecipeSlots, ProgressRecipe, ProgressRecipeProps,
    ProgressRecipeSlots, RadioGroupRecipe, RadioGroupRecipeProps, RadioGroupRecipeSlots,
    SliderRecipe, SliderRecipeProps, SliderRecipeSlots, SwitchRecipe, SwitchRecipeProps,
    SwitchRecipeSlots,
};
use super::navigation::{
    AppShellRecipe, AppShellRecipeProps, AppShellRecipeSlots, BreadcrumbRecipe,
    BreadcrumbRecipeProps, BreadcrumbRecipeSlots, NavbarRecipe, NavbarRecipeProps,
    NavbarRecipeSlots, SidebarRecipe, SidebarRecipeProps, SidebarRecipeSlots, SkipLinkRecipe,
    SkipLinkRecipeProps, SkipLinkRecipeSlots, ToolbarRecipe, ToolbarRecipeProps,
    ToolbarRecipeSlots,
};
#[cfg(feature = "overlays")]
use super::overlays::{
    ComboboxRecipeProps, ComboboxRecipeSlots, ContextMenuRecipeProps, ContextMenuRecipeSlots,
    DropdownMenuRecipeProps, DropdownMenuRecipeSlots, HoverCardRecipe, HoverCardRecipeProps,
    HoverCardRecipeSlots, PopoverRecipeProps, PopoverRecipeSlots, SelectRecipeProps,
    SelectRecipeSlots, ToastRecipeProps, ToastRecipeSlots, TooltipRecipe, TooltipRecipeProps,
    TooltipRecipeSlots,
};
#[cfg(feature = "overlays")]
use super::sheets::{
    BottomSheetRecipe, BottomSheetRecipeProps, BottomSheetRecipeSlots, SheetDockRecipe,
    SheetDockRecipeProps, SheetDockRecipeSlots, SheetRecipe, SheetRecipeProps, SheetRecipeSlots,
};
use crate::theme::{PlatformLook, Skin};

/// Shared resolver function type for one component's multi-part slot recipe.
pub type RecipeResolver<P, S> = Arc<dyn Fn(&P) -> S + Send + Sync>;

#[inline]
fn opt_resolver_eq<P, S>(
    a: &Option<RecipeResolver<P, S>>,
    b: &Option<RecipeResolver<P, S>>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// Defines `RecipeOverrides` along with `PartialEq`, `Eq`, `is_empty()`, and the per-widget
/// `.with_<name>_recipe(...)`, `.extend_<name>(...)`, and `.resolve_<name>(...)` methods on
/// [`RecipeTheme`] from one single-sourced table.
macro_rules! define_recipe_theme_slots {
    ($(
        $(#[$meta:meta])*
        $field:ident => (
            $with_fn:ident,
            $extend_fn:ident,
            $resolve_fn:ident,
            $base_fn:expr,
            $props:ty,
            $slots:ty,
            $doc_target:literal
        )
    ),* $(,)?) => {
        #[derive(Clone, Default)]
        struct RecipeOverrides {
            $(
                $(#[$meta])*
                $field: Option<RecipeResolver<$props, $slots>>,
            )*
        }

        impl RecipeOverrides {
            fn is_empty(&self) -> bool {
                $(
                    $(#[$meta])*
                    if self.$field.is_some() {
                        return false;
                    }
                )*
                true
            }
        }

        impl PartialEq for RecipeOverrides {
            fn eq(&self, other: &Self) -> bool {
                $(
                    $(#[$meta])*
                    if !opt_resolver_eq(&self.$field, &other.$field) {
                        return false;
                    }
                )*
                true
            }
        }

        impl Eq for RecipeOverrides {}

        impl RecipeTheme {
            $(
                $(#[$meta])*
                #[doc = concat!("Replaces the ", $doc_target, " recipe with any [`SlotRecipe`] matching [`", stringify!($props), "`].")]
                pub fn $with_fn<R>(mut self, recipe: R) -> Self
                where
                    R: SlotRecipe<Variants = $props, Slots = $slots> + Send + Sync + 'static,
                {
                    let ov = self.overrides_mut();
                    ov.$field = Some(Arc::new(move |props| recipe.resolve_slots(props)));
                    self
                }

                $(#[$meta])*
                #[doc = concat!("Layers a customization closure on top of the current ", $doc_target, " recipe.")]
                pub fn $extend_fn(
                    mut self,
                    f: impl Fn(&$props, &mut $slots) + Send + Sync + 'static,
                ) -> Self {
                    let ov = self.overrides_mut();
                    let prev = ov.$field.take();
                    ov.$field = Some(Arc::new(move |props| {
                        let mut slots = match prev {
                            Some(ref p) => p(props),
                            None => ($base_fn)(props),
                        };
                        f(props, &mut slots);
                        slots
                    }));
                    self
                }

                $(#[$meta])*
                #[doc = concat!("Resolves the ", $doc_target, " recipe slots for `props`.")]
                #[inline]
                pub fn $resolve_fn(&self, props: &$props) -> $slots {
                    let tuned = props.tune_skin_look(self.skin, self.terminal);
                    if let Some(ref ov) = self.overrides
                        && let Some(ref f) = ov.$field
                    {
                        return f(&tuned);
                    }
                    ($base_fn)(&tuned)
                }
            )*
        }
    };
}

/// Swappable registry of core component slot recipes provided via [`super::RecipeThemeProvider`].
///
/// Default, platform-look, and skin themes perform zero heap allocations and O(1) clones; widget
/// recipes resolve lazily on first use so unused controls dead-code-eliminate cleanly. Apps can
/// swap any single control's recipe via `.with_*_recipe(...)`, layer adjustments with
/// `.extend_*(...)`, or select an aesthetic skin with [`Self::for_skin`].
#[derive(Clone, Default)]
pub struct RecipeTheme {
    skin: Skin,
    terminal: bool,
    overrides: Option<Arc<RecipeOverrides>>,
}

impl PartialEq for RecipeTheme {
    fn eq(&self, other: &Self) -> bool {
        if self.skin != other.skin || self.terminal != other.terminal {
            return false;
        }
        match (&self.overrides, &other.overrides) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || *a == *b,
            (Some(a), None) | (None, Some(a)) => a.is_empty(),
        }
    }
}

impl Eq for RecipeTheme {}

impl fmt::Debug for RecipeTheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecipeTheme")
            .field("skin", &self.skin)
            .field("terminal", &self.terminal)
            .field("has_overrides", &self.overrides.is_some())
            .finish_non_exhaustive()
    }
}

impl RecipeTheme {
    /// Creates the default built-in [`RecipeTheme`] with zero heap allocations.
    #[inline]
    pub const fn new() -> Self {
        Self {
            skin: Skin::Precision,
            terminal: false,
            overrides: None,
        }
    }

    /// Returns a [`RecipeTheme`] tuned for `look`.
    ///
    /// [`PlatformLook::Terminal`] returns cell-aligned single-row badges, triggers, and compact
    /// bordered popovers with solid highlight bars; all other looks return [`Self::default`].
    /// Zero heap allocations and O(1) clone.
    #[inline]
    pub const fn for_platform_look(look: PlatformLook) -> Self {
        Self {
            skin: Skin::Precision,
            terminal: matches!(look, PlatformLook::Terminal),
            overrides: None,
        }
    }

    /// Returns a curated [`RecipeTheme`] tuned for `skin` (e.g. pill controls for
    /// [`Skin::Soft`], crisp editorial radii for [`Skin::Editorial`]).
    /// Zero heap allocations and O(1) clone.
    #[inline]
    pub const fn for_skin(skin: Skin) -> Self {
        Self {
            skin,
            terminal: false,
            overrides: None,
        }
    }

    /// Returns a [`RecipeTheme`] combining `skin` with `look` (enabling cell-aligned terminal
    /// recipes when `look` is [`PlatformLook::Terminal`]). Zero heap allocations and O(1) clone.
    #[inline]
    pub const fn for_skin_and_look(skin: Skin, look: PlatformLook) -> Self {
        Self {
            skin,
            terminal: matches!(look, PlatformLook::Terminal),
            overrides: None,
        }
    }

    /// Returns the active [`Skin`] of this recipe theme.
    #[inline]
    pub const fn skin(&self) -> Skin {
        self.skin
    }

    /// Returns `true` when this recipe theme is tuned for [`PlatformLook::Terminal`].
    #[inline]
    pub const fn is_terminal(&self) -> bool {
        self.terminal
    }

    fn overrides_mut(&mut self) -> &mut RecipeOverrides {
        let arc = self
            .overrides
            .get_or_insert_with(|| Arc::new(RecipeOverrides::default()));
        Arc::make_mut(arc)
    }
}

define_recipe_theme_slots! {
    #[cfg(feature = "button")]
    button => (
        with_button_recipe,
        extend_button,
        resolve_button,
        base_resolve::button,
        ButtonRecipeProps,
        ButtonRecipeSlots,
        "[`crate::Button`]"
    ),
    #[cfg(feature = "button")]
    icon_button => (
        with_icon_button_recipe,
        extend_icon_button,
        resolve_icon_button,
        base_resolve::icon_button,
        IconButtonRecipeProps,
        IconButtonRecipeSlots,
        "[`crate::IconButton`]"
    ),
    badge => (
        with_badge_recipe,
        extend_badge,
        resolve_badge,
        base_resolve::badge,
        BadgeRecipeProps,
        BadgeRecipeSlots,
        "[`crate::Badge`]"
    ),
    card => (
        with_card_recipe,
        extend_card,
        resolve_card,
        base_resolve::card,
        CardRecipeProps,
        CardRecipeSlots,
        "[`crate::Card`]"
    ),
    input => (
        with_input_recipe,
        extend_input,
        resolve_input,
        base_resolve::input,
        InputRecipeProps,
        InputRecipeSlots,
        "`Input`"
    ),
    dialog => (with_dialog_recipe, extend_dialog, resolve_dialog, |p: &DialogRecipeProps| DialogRecipe.resolve_slots(p), DialogRecipeProps, DialogRecipeSlots, "`Dialog`"),
    tabs => (with_tabs_recipe, extend_tabs, resolve_tabs, |p: &TabsRecipeProps| TabsRecipe.resolve_slots(p), TabsRecipeProps, TabsRecipeSlots, "`TabsRoot`"),
    switch => (with_switch_recipe, extend_switch, resolve_switch, |p: &SwitchRecipeProps| SwitchRecipe.resolve_slots(p), SwitchRecipeProps, SwitchRecipeSlots, "`Switch`"),
    checkbox => (with_checkbox_recipe, extend_checkbox, resolve_checkbox, |p: &CheckboxRecipeProps| CheckboxRecipe.resolve_slots(p), CheckboxRecipeProps, CheckboxRecipeSlots, "`Checkbox`"),
    slider => (with_slider_recipe, extend_slider, resolve_slider, |p: &SliderRecipeProps| SliderRecipe.resolve_slots(p), SliderRecipeProps, SliderRecipeSlots, "[`crate::Slider`]"),
    radio_group => (with_radio_group_recipe, extend_radio_group, resolve_radio_group, |p: &RadioGroupRecipeProps| RadioGroupRecipe.resolve_slots(p), RadioGroupRecipeProps, RadioGroupRecipeSlots, "`RadioGroup`"),
    progress => (with_progress_recipe, extend_progress, resolve_progress, |p: &ProgressRecipeProps| ProgressRecipe.resolve_slots(p), ProgressRecipeProps, ProgressRecipeSlots, "`Progress`"),
    gauge => (with_gauge_recipe, extend_gauge, resolve_gauge, |p: &GaugeRecipeProps| GaugeRecipe.resolve_slots(p), GaugeRecipeProps, GaugeRecipeSlots, "`Gauge`"),
    pin_input => (with_pin_input_recipe, extend_pin_input, resolve_pin_input, |p: &PinInputRecipeProps| PinInputRecipe.resolve_slots(p), PinInputRecipeProps, PinInputRecipeSlots, "`PinInput`"),
    password_input => (with_password_input_recipe, extend_password_input, resolve_password_input, |p: &PasswordInputRecipeProps| PasswordInputRecipe.resolve_slots(p), PasswordInputRecipeProps, PasswordInputRecipeSlots, "`PasswordInput`"),
    skeleton => (with_skeleton_recipe, extend_skeleton, resolve_skeleton, |p: &SkeletonRecipeProps| SkeletonRecipe.resolve_slots(p), SkeletonRecipeProps, SkeletonRecipeSlots, "[`crate::Skeleton`]"),
    spinner => (with_spinner_recipe, extend_spinner, resolve_spinner, |p: &SpinnerRecipeProps| SpinnerRecipe.resolve_slots(p), SpinnerRecipeProps, SpinnerRecipeSlots, "[`crate::Spinner`]"),
    empty_state => (with_empty_state_recipe, extend_empty_state, resolve_empty_state, |p: &EmptyStateRecipeProps| EmptyStateRecipe.resolve_slots(p), EmptyStateRecipeProps, EmptyStateRecipeSlots, "[`crate::EmptyState`]"),
    alert_dialog => (with_alert_dialog_recipe, extend_alert_dialog, resolve_alert_dialog, |p: &AlertDialogRecipeProps| AlertDialogRecipe.resolve_slots(p), AlertDialogRecipeProps, AlertDialogRecipeSlots, "`AlertDialog`"),
    toggle => (with_toggle_recipe, extend_toggle, resolve_toggle, |p: &ToggleRecipeProps| ToggleRecipe.resolve_slots(p), ToggleRecipeProps, ToggleRecipeSlots, "`Toggle`"),
    hold_to_confirm => (with_hold_to_confirm_recipe, extend_hold_to_confirm, resolve_hold_to_confirm, |p: &HoldToConfirmRecipeProps| HoldToConfirmRecipe.resolve_slots(p), HoldToConfirmRecipeProps, HoldToConfirmRecipeSlots, "`HoldToConfirm`"),
    accordion => (with_accordion_recipe, extend_accordion, resolve_accordion, |p: &AccordionRecipeProps| AccordionRecipe.resolve_slots(p), AccordionRecipeProps, AccordionRecipeSlots, "`Accordion`"),
    collapsible => (with_collapsible_recipe, extend_collapsible, resolve_collapsible, |p: &CollapsibleRecipeProps| CollapsibleRecipe.resolve_slots(p), CollapsibleRecipeProps, CollapsibleRecipeSlots, "[`crate::Collapsible`]"),
    table => (with_table_recipe, extend_table, resolve_table, |p: &TableRecipeProps| TableRecipe.resolve_slots(p), TableRecipeProps, TableRecipeSlots, "[`crate::Table`]"),
    date_picker => (with_date_picker_recipe, extend_date_picker, resolve_date_picker, |p: &DatePickerRecipeProps| DatePickerRecipe.resolve_slots(p), DatePickerRecipeProps, DatePickerRecipeSlots, "`DatePicker`"),
    separator => (with_separator_recipe, extend_separator, resolve_separator, |p: &SeparatorRecipeProps| SeparatorRecipe.resolve_slots(p), SeparatorRecipeProps, SeparatorRecipeSlots, "[`crate::Separator`]"),
    navbar => (with_navbar_recipe, extend_navbar, resolve_navbar, |p: &NavbarRecipeProps| NavbarRecipe.resolve_slots(p), NavbarRecipeProps, NavbarRecipeSlots, "[`crate::Navbar`]"),
    toolbar => (with_toolbar_recipe, extend_toolbar, resolve_toolbar, |p: &ToolbarRecipeProps| ToolbarRecipe.resolve_slots(p), ToolbarRecipeProps, ToolbarRecipeSlots, "[`crate::Toolbar`]"),
    app_shell => (with_app_shell_recipe, extend_app_shell, resolve_app_shell, |p: &AppShellRecipeProps| AppShellRecipe.resolve_slots(p), AppShellRecipeProps, AppShellRecipeSlots, "[`crate::AppShell`]"),
    sidebar => (with_sidebar_recipe, extend_sidebar, resolve_sidebar, |p: &SidebarRecipeProps| SidebarRecipe.resolve_slots(p), SidebarRecipeProps, SidebarRecipeSlots, "[`crate::Sidebar`]"),
    breadcrumb => (with_breadcrumb_recipe, extend_breadcrumb, resolve_breadcrumb, |p: &BreadcrumbRecipeProps| BreadcrumbRecipe.resolve_slots(p), BreadcrumbRecipeProps, BreadcrumbRecipeSlots, "[`crate::Breadcrumb`]"),
    skip_link => (with_skip_link_recipe, extend_skip_link, resolve_skip_link, |p: &SkipLinkRecipeProps| SkipLinkRecipe.resolve_slots(p), SkipLinkRecipeProps, SkipLinkRecipeSlots, "[`crate::SkipLink`]"),
    #[cfg(feature = "overlays")]
    select => (
        with_select_recipe,
        extend_select,
        resolve_select,
        base_resolve::select,
        SelectRecipeProps,
        SelectRecipeSlots,
        "[`crate::Select`]"
    ),
    #[cfg(feature = "overlays")]
    combobox => (
        with_combobox_recipe,
        extend_combobox,
        resolve_combobox,
        base_resolve::combobox,
        ComboboxRecipeProps,
        ComboboxRecipeSlots,
        "`Combobox`"
    ),
    #[cfg(feature = "overlays")]
    sheet => (
        with_sheet_recipe,
        extend_sheet,
        resolve_sheet,
        |props: &SheetRecipeProps| SheetRecipe.resolve_slots(props),
        SheetRecipeProps,
        SheetRecipeSlots,
        "[`crate::Sheet`]"
    ),
    #[cfg(feature = "overlays")]
    sheet_dock => (
        with_sheet_dock_recipe,
        extend_sheet_dock,
        resolve_sheet_dock,
        |props: &SheetDockRecipeProps| SheetDockRecipe.resolve_slots(props),
        SheetDockRecipeProps,
        SheetDockRecipeSlots,
        "[`crate::SheetDock`]"
    ),
    #[cfg(feature = "overlays")]
    bottom_sheet => (
        with_bottom_sheet_recipe,
        extend_bottom_sheet,
        resolve_bottom_sheet,
        |props: &BottomSheetRecipeProps| BottomSheetRecipe.resolve_slots(props),
        BottomSheetRecipeProps,
        BottomSheetRecipeSlots,
        "[`crate::BottomSheet`]"
    ),
    #[cfg(feature = "overlays")]
    popover => (
        with_popover_recipe,
        extend_popover,
        resolve_popover,
        base_resolve::popover,
        PopoverRecipeProps,
        PopoverRecipeSlots,
        "[`crate::Popover`]"
    ),
    #[cfg(feature = "overlays")]
    dropdown_menu => (
        with_dropdown_menu_recipe,
        extend_dropdown_menu,
        resolve_dropdown_menu,
        base_resolve::dropdown_menu,
        DropdownMenuRecipeProps,
        DropdownMenuRecipeSlots,
        "[`crate::DropdownMenu`]"
    ),
    #[cfg(feature = "overlays")]
    context_menu => (
        with_context_menu_recipe,
        extend_context_menu,
        resolve_context_menu,
        base_resolve::context_menu,
        ContextMenuRecipeProps,
        ContextMenuRecipeSlots,
        "[`crate::ContextMenu`]"
    ),
    #[cfg(feature = "overlays")]
    hover_card => (
        with_hover_card_recipe,
        extend_hover_card,
        resolve_hover_card,
        |props: &HoverCardRecipeProps| HoverCardRecipe.resolve_slots(props),
        HoverCardRecipeProps,
        HoverCardRecipeSlots,
        "[`crate::HoverCard`]"
    ),
    #[cfg(feature = "overlays")]
    tooltip => (
        with_tooltip_recipe,
        extend_tooltip,
        resolve_tooltip,
        |props: &TooltipRecipeProps| TooltipRecipe.resolve_slots(props),
        TooltipRecipeProps,
        TooltipRecipeSlots,
        "[`crate::Tooltip`]"
    ),
    #[cfg(feature = "overlays")]
    toast => (
        with_toast_recipe,
        extend_toast,
        resolve_toast,
        base_resolve::toast,
        ToastRecipeProps,
        ToastRecipeSlots,
        "[`crate::ToastViewport`]"
    ),
}
