//! Curated [`StylePreset`] design-system presets, compile-time multi-part `recipe!` definitions
//! for flagship controls, and swappable [`RecipeTheme`] subtree context.

mod controls;
mod presets;

use std::fmt;
use std::sync::{Arc, LazyLock};

use nativeview_reactive::{create_effect, provide_context, try_use_context, untrack, LocalSignal};
use nativeview_style::{tw, SlotRecipe, StyleSpec};
use nativeview_view::{component, AnyView, Prop, View};

pub use controls::{
    BadgeRecipe, BadgeRecipeProps, BadgeRecipeResolved, BadgeRecipeSlots, BadgeSlots,
    ButtonRecipe, ButtonRecipeProps, ButtonRecipeResolved, ButtonRecipeSlots, ButtonSlots,
    CardRecipe, CardRecipeProps, CardRecipeResolved, CardRecipeSlots, CardSlots, CheckboxRecipe,
    CheckboxRecipeProps, CheckboxRecipeResolved, CheckboxRecipeSlots, CheckboxSlots, DialogRecipe,
    DialogRecipeProps, DialogRecipeResolved, DialogRecipeSlots, DialogSlots, InputRecipe,
    InputRecipeProps, InputRecipeResolved, InputRecipeSlots, InputSlots, SwitchRecipe,
    SwitchRecipeProps, SwitchRecipeResolved, SwitchRecipeSlots, SwitchSlots, TabsRecipe,
    TabsRecipeProps, TabsRecipeResolved, TabsRecipeSlots, TabsSlots,
};
pub use presets::StylePreset;

/// Shared resolver function type for one component's multi-part slot recipe.
pub type RecipeResolver<P, S> = Arc<dyn Fn(&P) -> S + Send + Sync>;

/// Swappable registry of flagship component slot recipes provided via [`RecipeThemeProvider`].
///
/// Cloning is O(1) (`Arc::clone` per component resolver). Apps can swap any single control's
/// recipe via `.with_*_recipe(...)`, layer adjustments with `.extend_*(...)`, or select an entire
/// preset language with [`Self::for_preset`].
#[derive(Clone)]
pub struct RecipeTheme {
    /// Resolver for [`crate::Button`] slots.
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
}

impl fmt::Debug for RecipeTheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecipeTheme").finish_non_exhaustive()
    }
}

static DEFAULT_RECIPE_THEME: LazyLock<RecipeTheme> = LazyLock::new(|| RecipeTheme {
    button: Arc::new(|props| ButtonRecipe.resolve_slots(props)),
    badge: Arc::new(|props| BadgeRecipe.resolve_slots(props)),
    card: Arc::new(|props| CardRecipe.resolve_slots(props)),
    input: Arc::new(|props| InputRecipe.resolve_slots(props)),
    dialog: Arc::new(|props| DialogRecipe.resolve_slots(props)),
    tabs: Arc::new(|props| TabsRecipe.resolve_slots(props)),
    switch: Arc::new(|props| SwitchRecipe.resolve_slots(props)),
    checkbox: Arc::new(|props| CheckboxRecipe.resolve_slots(props)),
});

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

    /// Returns a curated [`RecipeTheme`] tuned for `preset` (e.g. pill controls for
    /// [`StylePreset::Soft`], crisp editorial radii for [`StylePreset::Editorial`]).
    pub fn for_preset(preset: StylePreset) -> Self {
        match preset {
            StylePreset::Precision | StylePreset::HighContrast => Self::default(),
            StylePreset::Shadcn => Self::default()
                .extend_button(|_, slots| {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-md shadow-xs"));
                })
                .extend_card(|_, slots| {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-lg shadow-xs"));
                }),
            StylePreset::Editorial => Self::default()
                .extend_button(|_, slots| {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-xs"));
                    slots.label = core::mem::take(&mut slots.label).merge(tw!("tracking-wide"));
                })
                .extend_card(|_, slots| {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-sm"));
                })
                .extend_badge(|_, slots| {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-xs"));
                }),
            StylePreset::Soft => Self::default()
                .extend_button(|_, slots| {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-full"));
                })
                .extend_card(|_, slots| {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-2xl p-5"));
                })
                .extend_input(|_, slots| {
                    slots.field = core::mem::take(&mut slots.field).merge(tw!("rounded-xl"));
                }),
        }
    }

    /// Replaces the [`crate::Button`] recipe with any [`SlotRecipe`] matching [`ButtonRecipeProps`].
    pub fn with_button_recipe<R>(mut self, recipe: R) -> Self
    where
        R: SlotRecipe<Variants = ButtonRecipeProps, Slots = ButtonRecipeSlots>
            + Send
            + Sync
            + 'static,
    {
        self.button = Arc::new(move |props| recipe.resolve_slots(props));
        self
    }

    /// Layers a customization closure on top of the current [`crate::Button`] recipe.
    pub fn extend_button(
        mut self,
        f: impl Fn(&ButtonRecipeProps, &mut ButtonRecipeSlots) + Send + Sync + 'static,
    ) -> Self {
        let prev = self.button;
        self.button = Arc::new(move |props| {
            let mut slots = prev(props);
            f(props, &mut slots);
            slots
        });
        self
    }

    /// Replaces the [`crate::Badge`] recipe.
    pub fn with_badge_recipe<R>(mut self, recipe: R) -> Self
    where
        R: SlotRecipe<Variants = BadgeRecipeProps, Slots = BadgeRecipeSlots>
            + Send
            + Sync
            + 'static,
    {
        self.badge = Arc::new(move |props| recipe.resolve_slots(props));
        self
    }

    /// Layers a customization closure on top of the current [`crate::Badge`] recipe.
    pub fn extend_badge(
        mut self,
        f: impl Fn(&BadgeRecipeProps, &mut BadgeRecipeSlots) + Send + Sync + 'static,
    ) -> Self {
        let prev = self.badge;
        self.badge = Arc::new(move |props| {
            let mut slots = prev(props);
            f(props, &mut slots);
            slots
        });
        self
    }

    /// Replaces the [`crate::Card`] recipe.
    pub fn with_card_recipe<R>(mut self, recipe: R) -> Self
    where
        R: SlotRecipe<Variants = CardRecipeProps, Slots = CardRecipeSlots> + Send + Sync + 'static,
    {
        self.card = Arc::new(move |props| recipe.resolve_slots(props));
        self
    }

    /// Layers a customization closure on top of the current [`crate::Card`] recipe.
    pub fn extend_card(
        mut self,
        f: impl Fn(&CardRecipeProps, &mut CardRecipeSlots) + Send + Sync + 'static,
    ) -> Self {
        let prev = self.card;
        self.card = Arc::new(move |props| {
            let mut slots = prev(props);
            f(props, &mut slots);
            slots
        });
        self
    }

    /// Replaces the [`crate::Input`] recipe.
    pub fn with_input_recipe<R>(mut self, recipe: R) -> Self
    where
        R: SlotRecipe<Variants = InputRecipeProps, Slots = InputRecipeSlots>
            + Send
            + Sync
            + 'static,
    {
        self.input = Arc::new(move |props| recipe.resolve_slots(props));
        self
    }

    /// Layers a customization closure on top of the current [`crate::Input`] recipe.
    pub fn extend_input(
        mut self,
        f: impl Fn(&InputRecipeProps, &mut InputRecipeSlots) + Send + Sync + 'static,
    ) -> Self {
        let prev = self.input;
        self.input = Arc::new(move |props| {
            let mut slots = prev(props);
            f(props, &mut slots);
            slots
        });
        self
    }

    /// Replaces the [`crate::Dialog`] recipe.
    pub fn with_dialog_recipe<R>(mut self, recipe: R) -> Self
    where
        R: SlotRecipe<Variants = DialogRecipeProps, Slots = DialogRecipeSlots>
            + Send
            + Sync
            + 'static,
    {
        self.dialog = Arc::new(move |props| recipe.resolve_slots(props));
        self
    }

    /// Layers a customization closure on top of the current [`crate::Dialog`] recipe.
    pub fn extend_dialog(
        mut self,
        f: impl Fn(&DialogRecipeProps, &mut DialogRecipeSlots) + Send + Sync + 'static,
    ) -> Self {
        let prev = self.dialog;
        self.dialog = Arc::new(move |props| {
            let mut slots = prev(props);
            f(props, &mut slots);
            slots
        });
        self
    }

    /// Replaces the [`crate::TabsRoot`] recipe.
    pub fn with_tabs_recipe<R>(mut self, recipe: R) -> Self
    where
        R: SlotRecipe<Variants = TabsRecipeProps, Slots = TabsRecipeSlots> + Send + Sync + 'static,
    {
        self.tabs = Arc::new(move |props| recipe.resolve_slots(props));
        self
    }

    /// Layers a customization closure on top of the current [`crate::TabsRoot`] recipe.
    pub fn extend_tabs(
        mut self,
        f: impl Fn(&TabsRecipeProps, &mut TabsRecipeSlots) + Send + Sync + 'static,
    ) -> Self {
        let prev = self.tabs;
        self.tabs = Arc::new(move |props| {
            let mut slots = prev(props);
            f(props, &mut slots);
            slots
        });
        self
    }

    /// Replaces the [`crate::Switch`] recipe.
    pub fn with_switch_recipe<R>(mut self, recipe: R) -> Self
    where
        R: SlotRecipe<Variants = SwitchRecipeProps, Slots = SwitchRecipeSlots>
            + Send
            + Sync
            + 'static,
    {
        self.switch = Arc::new(move |props| recipe.resolve_slots(props));
        self
    }

    /// Layers a customization closure on top of the current [`crate::Switch`] recipe.
    pub fn extend_switch(
        mut self,
        f: impl Fn(&SwitchRecipeProps, &mut SwitchRecipeSlots) + Send + Sync + 'static,
    ) -> Self {
        let prev = self.switch;
        self.switch = Arc::new(move |props| {
            let mut slots = prev(props);
            f(props, &mut slots);
            slots
        });
        self
    }

    /// Replaces the [`crate::Checkbox`] recipe.
    pub fn with_checkbox_recipe<R>(mut self, recipe: R) -> Self
    where
        R: SlotRecipe<Variants = CheckboxRecipeProps, Slots = CheckboxRecipeSlots>
            + Send
            + Sync
            + 'static,
    {
        self.checkbox = Arc::new(move |props| recipe.resolve_slots(props));
        self
    }

    /// Layers a customization closure on top of the current [`crate::Checkbox`] recipe.
    pub fn extend_checkbox(
        mut self,
        f: impl Fn(&CheckboxRecipeProps, &mut CheckboxRecipeSlots) + Send + Sync + 'static,
    ) -> Self {
        let prev = self.checkbox;
        self.checkbox = Arc::new(move |props| {
            let mut slots = prev(props);
            f(props, &mut slots);
            slots
        });
        self
    }
}

/// Provides a swappable [`RecipeTheme`] to its descendant subtree without touching component call
/// sites.
#[component]
pub fn RecipeThemeProvider(
    #[prop(default)] theme: Prop<RecipeTheme>,
    children: AnyView,
) -> impl View {
    let reactive = theme.is_reactive();
    let initial = untrack(|| theme.get());
    let sig = LocalSignal::new(initial);
    provide_context(sig);
    if reactive {
        create_effect(move || {
            sig.set(theme.get());
        });
    }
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

/// Helper merging an optional consumer slot override and optional root `class` on top of a recipe
/// slot [`StyleSpec`] left-to-right via O(1) [`StyleSpec::merge`].
#[inline]
pub(crate) fn merge_slot_and_class(
    recipe_slot: StyleSpec,
    slot_override: StyleSpec,
    class_override: StyleSpec,
) -> StyleSpec {
    recipe_slot.merge(slot_override).merge(class_override)
}
