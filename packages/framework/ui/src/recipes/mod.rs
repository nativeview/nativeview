//! Compile-time multi-part `recipe!` definitions for core controls and swappable [`RecipeTheme`]
//! subtree context tuned by [`crate::Skin`] and [`crate::PlatformLook`].

mod base_resolve;
mod controls;
mod data;
mod feedback;
mod forms;
mod navigation;
#[cfg(feature = "overlays")]
mod overlays;
#[cfg(feature = "overlays")]
mod sheets;
mod theme;

use nativeview_reactive::{LocalSignal, create_effect, provide_context, try_use_context, untrack};
use nativeview_style::StyleSpec;
use nativeview_view::{AnyView, Prop, View, component};

pub use controls::{
    BadgeRecipe, BadgeRecipeProps, BadgeRecipeResolved, BadgeRecipeSlots, BadgeSlots, CardRecipe,
    CardRecipeProps, CardRecipeResolved, CardRecipeSlots, CardSlots, DialogRecipe,
    DialogRecipeProps, DialogRecipeResolved, DialogRecipeSlots, DialogSlots, InputRecipe,
    InputRecipeProps, InputRecipeResolved, InputRecipeSlots, InputSlots, TabsRecipe,
    TabsRecipeProps, TabsRecipeResolved, TabsRecipeSlots, TabsSlots,
};
#[cfg(feature = "button")]
pub use controls::{
    ButtonRecipe, ButtonRecipeProps, ButtonRecipeResolved, ButtonRecipeSlots, ButtonSlots,
    IconButtonRecipe, IconButtonRecipeProps, IconButtonRecipeResolved, IconButtonRecipeSlots,
    IconButtonSlots,
};
pub use data::{
    AccordionRecipe, AccordionRecipeProps, AccordionRecipeResolved, AccordionRecipeSlots,
    AccordionSlots, CollapsibleRecipe, CollapsibleRecipeProps, CollapsibleRecipeResolved,
    CollapsibleRecipeSlots, CollapsibleSlots, DatePickerRecipe, DatePickerRecipeProps,
    DatePickerRecipeResolved, DatePickerRecipeSlots, DatePickerSlots, SeparatorRecipe,
    SeparatorRecipeProps, SeparatorRecipeResolved, SeparatorRecipeSlots, SeparatorSlots,
    TableRecipe, TableRecipeProps, TableRecipeResolved, TableRecipeSlots, TableSlots,
};
pub use feedback::{
    AlertDialogRecipe, AlertDialogRecipeProps, AlertDialogRecipeResolved, AlertDialogRecipeSlots,
    AlertDialogSlots, EmptyStateRecipe, EmptyStateRecipeProps, EmptyStateRecipeResolved,
    EmptyStateRecipeSlots, EmptyStateSlots, HoldToConfirmRecipe, HoldToConfirmRecipeProps,
    HoldToConfirmRecipeResolved, HoldToConfirmRecipeSlots, HoldToConfirmSlots, SkeletonRecipe,
    SkeletonRecipeProps, SkeletonRecipeResolved, SkeletonRecipeSlots, SkeletonSlots, SpinnerRecipe,
    SpinnerRecipeProps, SpinnerRecipeResolved, SpinnerRecipeSlots, SpinnerSlots, ToggleRecipe,
    ToggleRecipeProps, ToggleRecipeResolved, ToggleRecipeSlots, ToggleSlots,
};
pub use forms::{
    CheckboxRecipe, CheckboxRecipeProps, CheckboxRecipeResolved, CheckboxRecipeSlots,
    CheckboxSlots, GaugeRecipe, GaugeRecipeProps, GaugeRecipeResolved, GaugeRecipeSlots,
    GaugeSlots, PasswordInputRecipe, PasswordInputRecipeProps, PasswordInputRecipeResolved,
    PasswordInputRecipeSlots, PasswordInputSlots, PinInputRecipe, PinInputRecipeProps,
    PinInputRecipeResolved, PinInputRecipeSlots, PinInputSlots, ProgressRecipe,
    ProgressRecipeProps, ProgressRecipeResolved, ProgressRecipeSlots, ProgressSlots,
    RadioGroupRecipe, RadioGroupRecipeProps, RadioGroupRecipeResolved, RadioGroupRecipeSlots,
    RadioGroupSlots, SliderRecipe, SliderRecipeProps, SliderRecipeResolved, SliderRecipeSlots,
    SliderSlots, SwitchRecipe, SwitchRecipeProps, SwitchRecipeResolved, SwitchRecipeSlots,
    SwitchSlots,
};
pub use navigation::{
    AppShellRecipe, AppShellRecipeProps, AppShellRecipeResolved, AppShellRecipeSlots,
    AppShellSlots, BreadcrumbRecipe, BreadcrumbRecipeProps, BreadcrumbRecipeResolved,
    BreadcrumbRecipeSlots, BreadcrumbSlots, NavbarRecipe, NavbarRecipeProps, NavbarRecipeResolved,
    NavbarRecipeSlots, NavbarSlots, SidebarRecipe, SidebarRecipeProps, SidebarRecipeResolved,
    SidebarRecipeSlots, SidebarSlots, SkipLinkRecipe, SkipLinkRecipeProps, SkipLinkRecipeResolved,
    SkipLinkRecipeSlots, SkipLinkSlots, ToolbarRecipe, ToolbarRecipeProps, ToolbarRecipeResolved,
    ToolbarRecipeSlots, ToolbarSlots,
};
#[cfg(feature = "overlays")]
pub use overlays::{
    ComboboxRecipe, ComboboxRecipeProps, ComboboxRecipeResolved, ComboboxRecipeSlots,
    ComboboxSlots, ContextMenuRecipe, ContextMenuRecipeProps, ContextMenuRecipeResolved,
    ContextMenuRecipeSlots, ContextMenuSlots, DropdownMenuRecipe, DropdownMenuRecipeProps,
    DropdownMenuRecipeResolved, DropdownMenuRecipeSlots, DropdownMenuSlots, HoverCardRecipe,
    HoverCardRecipeProps, HoverCardRecipeResolved, HoverCardRecipeSlots, HoverCardSlots,
    PopoverRecipe, PopoverRecipeProps, PopoverRecipeResolved, PopoverRecipeSlots, PopoverSlots,
    SelectRecipe, SelectRecipeProps, SelectRecipeResolved, SelectRecipeSlots, SelectSlots,
    ToastRecipe, ToastRecipeProps, ToastRecipeResolved, ToastRecipeSlots, ToastSlots,
    TooltipRecipe, TooltipRecipeProps, TooltipRecipeResolved, TooltipRecipeSlots, TooltipSlots,
};
#[cfg(feature = "overlays")]
pub use sheets::{
    BottomSheetRecipe, BottomSheetRecipeProps, BottomSheetRecipeResolved, BottomSheetRecipeSlots,
    BottomSheetSlots, SheetDockRecipe, SheetDockRecipeProps, SheetDockRecipeResolved,
    SheetDockRecipeSlots, SheetDockSlots, SheetRecipe, SheetRecipeProps, SheetRecipeResolved,
    SheetRecipeSlots, SheetSlots,
};
pub use theme::{RecipeResolver, RecipeTheme};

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
    try_use_context::<LocalSignal<RecipeTheme>>().map_or_else(RecipeTheme::default, |sig| sig.get())
}

/// Returns the backing `LocalSignal<RecipeTheme>` of the nearest [`RecipeThemeProvider`], if mounted.
pub fn try_use_recipe_theme() -> Option<LocalSignal<RecipeTheme>> {
    try_use_context::<LocalSignal<RecipeTheme>>()
}

#[cfg(all(test, feature = "button", feature = "text-input"))]
mod skin_tests;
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
