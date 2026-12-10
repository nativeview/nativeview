//! Compile-time multi-part `recipe!` definitions and swappable [`MarkdownRecipeTheme`] subtree
//! context for `nativeview-markdown` components.
//!
//! All utility strings are parsed at Rust compile time (`[INV:zero-runtime-class-parsing]`).

use std::fmt;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use nativeview_reactive::{provide_context, try_use_context, LocalSignal};
use nativeview_style::{recipe, SlotRecipe};
pub(crate) use nativeview_ui::recipes::merge_slot_and_class;
use nativeview_ui::recipes::provide_reactive_theme_signal;
use nativeview_view::{component, AnyView, Prop, View};

recipe! {
    /// Multi-part slot recipe for prose rendered by [`crate::MarkdownView`],
    /// [`crate::StreamingMarkdownView`], [`crate::BlocksView`], and [`crate::InlinesView`].
    pub struct MarkdownProseRecipe {
        slots: {
            root,
            heading,
            paragraph,
            blockquote,
            blockquote_accent,
            list,
            list_item,
            list_marker,
            inline_code,
            link,
            thematic_break,
            image,
            math_block,
        },
        base: {
            root: "flex flex-col w-full min-w-0",
            heading: "flex flex-col w-full gap-1.5",
            paragraph: "w-full min-w-0",
            blockquote: "flex flex-row w-full min-w-0 gap-3 px-3.5 py-2.5 rounded-md bg-surface border border-border",
            blockquote_accent: "w-[3px] shrink-0 rounded-[2px] bg-info-text",
            list: "flex flex-col w-full gap-2 px-1",
            list_item: "flex flex-row w-full items-start gap-2.5",
            list_marker: "font-semibold",
            inline_code: "px-1 py-[1px] rounded-sm bg-subtle border border-border",
            link: "rounded-[3px] underline",
            thematic_break: "w-full",
            image: "max-w-full rounded-lg border border-border",
            math_block: "flex flex-row w-full min-w-0 items-center px-3.5 py-2.5 rounded-lg bg-surface border border-border",
        },
        variants: {},
        default_variants: {},
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::CodeBlockView`] and [`crate::HighlightedCodeView`].
    pub struct CodeBlockRecipe {
        slots: {
            root,
            header,
            title,
            lang_badge,
            copy_button,
            copy_label,
            body,
            line,
            line_marker,
            line_number,
        },
        base: {
            root: "relative flex flex-col w-full min-w-0 overflow-hidden rounded-[10px] border border-border bg-sunken",
            header: "flex flex-row w-full items-center justify-between px-3 py-2 bg-surface",
            title: "font-semibold text-foreground",
            lang_badge: "px-1.5 py-[2px] rounded-sm bg-subtle border border-border",
            copy_button: "px-[9px] py-1 rounded-md border",
            copy_label: "font-semibold",
            body: "flex flex-col w-full min-w-0 py-2.5",
            line: "flex flex-row w-full items-center px-2.5 py-[2px] gap-2",
            line_marker: "w-[2px] h-4 shrink-0 rounded-[1px]",
            line_number: "shrink-0 text-right text-muted-foreground",
        },
        variants: {},
        default_variants: {},
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::CalloutView`].
    pub struct CalloutRecipe {
        slots: {
            root,
            accent,
            header,
            icon_badge,
            title,
            body,
        },
        base: {
            root: "flex flex-row w-full gap-3 p-3.5 rounded-[10px] border",
            accent: "w-[3px] shrink-0 rounded-[2px]",
            header: "flex flex-row items-center gap-2",
            icon_badge: "px-1.5 py-[1px] rounded-sm border",
            title: "font-bold",
            body: "flex flex-col flex-1 min-w-0 gap-2",
        },
        variants: {
            kind: nativeview_mdx::CalloutKind {
                Tip => {
                    root: "bg-success-subtle border-success-border",
                    accent: "bg-success-border",
                    icon_badge: "border-success-border",
                    title: "text-success-text",
                },
                Info => {
                    root: "bg-info-subtle border-info-border",
                    accent: "bg-info-border",
                    icon_badge: "border-info-border",
                    title: "text-info-text",
                },
                Warning => {
                    root: "bg-warning-subtle border-warning-border",
                    accent: "bg-warning-border",
                    icon_badge: "border-warning-border",
                    title: "text-warning-text",
                },
                Danger => {
                    root: "bg-destructive-subtle border-destructive-border",
                    accent: "bg-destructive-border",
                    icon_badge: "border-destructive-border",
                    title: "text-destructive-text",
                },
                Note => {
                    root: "bg-accent border-border",
                    accent: "bg-border",
                    icon_badge: "border-border",
                    title: "text-accent-foreground",
                },
            },
        },
        default_variants: {
            kind: Info,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::MarkdownInput`].
    pub struct MarkdownInputRecipe {
        slots: {
            root,
            toolbar,
            toolbar_group,
            mode_group,
            editor_pane,
            preview_pane,
            mentions_bar,
            mention_option,
            status_bar,
        },
        base: {
            root: "flex flex-col w-full min-w-0 rounded-md border border-border bg-surface",
            toolbar: "flex flex-row flex-wrap w-full items-center justify-between gap-1.5 px-2 py-1.5 bg-subtle",
            toolbar_group: "flex flex-row flex-wrap items-center gap-1",
            mode_group: "flex flex-row items-center gap-1",
            editor_pane: "flex flex-col flex-1 w-full min-w-0",
            preview_pane: "flex-1 w-full min-w-0 p-2.5 bg-surface",
            mentions_bar: "flex flex-col w-full gap-0.5 p-1 bg-popover border border-border rounded-sm",
            mention_option: "flex flex-row items-center min-w-0 px-2 py-1 rounded-sm border border-transparent text-sm text-foreground cursor-pointer hover:bg-accent",
            status_bar: "flex flex-row items-center justify-end w-full gap-3 px-2 py-1 bg-subtle text-xs text-muted-foreground",
        },
        variants: {
            mode: crate::editor::MarkdownInputMode {
                Write => {},
                Preview => {},
                Split => {
                    editor_pane: "min-w-0",
                    preview_pane: "min-w-0",
                },
            },
            option_active: bool {
                true => {
                    mention_option: "bg-accent border-ring text-accent-foreground",
                },
            },
        },
        default_variants: {
            mode: Write,
            option_active: false,
        },
    }
}

/// Concise alias for [`MarkdownProseRecipeSlots`] used on `MarkdownView` / `StreamingMarkdownView` `slots:`.
pub type MarkdownProseSlots = MarkdownProseRecipeSlots;
/// Concise alias for [`CodeBlockRecipeSlots`] used on `CodeBlockView` / `HighlightedCodeView` `slots:`.
pub type CodeBlockSlots = CodeBlockRecipeSlots;
/// Concise alias for [`CalloutRecipeSlots`] used on `CalloutView` `slots:`.
pub type CalloutSlots = CalloutRecipeSlots;
/// Concise alias for [`MarkdownInputRecipeSlots`] used on `MarkdownInput` `slots:`.
pub type MarkdownInputSlots = MarkdownInputRecipeSlots;

/// Shared resolver function type for one Markdown component's multi-part slot recipe.
pub type MarkdownRecipeResolver<P, S> = Arc<dyn Fn(&P) -> S + Send + Sync>;

macro_rules! impl_markdown_recipe_theme_builders {
    ($(
        $field:ident => ($with_fn:ident, $extend_fn:ident, $props:ty, $slots:ty, $doc_target:literal)
    ),* $(,)?) => {
        impl MarkdownRecipeTheme {
            $(
                #[doc = concat!("Replaces the ", $doc_target, " recipe with any [`SlotRecipe`] matching [`", stringify!($props), "`].")]
                pub fn $with_fn<R>(mut self, recipe: R) -> Self
                where
                    R: SlotRecipe<Variants = $props, Slots = $slots> + Send + Sync + 'static,
                {
                    self.$field = Arc::new(move |props| recipe.resolve_slots(props));
                    self
                }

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

/// Swappable registry of Markdown component slot recipes provided via [`MarkdownThemeProvider`].
///
/// Cloning is O(1) (`Arc::clone` per resolver). Apps can replace any recipe via `.with_*_recipe(...)`
/// or layer adjustments with `.extend_*(...)`.
#[derive(Clone)]
pub struct MarkdownRecipeTheme {
    /// Resolver for [`MarkdownProseRecipe`] slots.
    pub prose: MarkdownRecipeResolver<MarkdownProseRecipeProps, MarkdownProseRecipeSlots>,
    /// Resolver for [`CodeBlockRecipe`] slots.
    pub code_block: MarkdownRecipeResolver<CodeBlockRecipeProps, CodeBlockRecipeSlots>,
    /// Resolver for [`CalloutRecipe`] slots.
    pub callout: MarkdownRecipeResolver<CalloutRecipeProps, CalloutRecipeSlots>,
    /// Resolver for [`MarkdownInputRecipe`] slots.
    pub input: MarkdownRecipeResolver<MarkdownInputRecipeProps, MarkdownInputRecipeSlots>,
}

impl fmt::Debug for MarkdownRecipeTheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MarkdownRecipeTheme").finish_non_exhaustive()
    }
}

static DEFAULT_MARKDOWN_RECIPE_THEME: LazyLock<MarkdownRecipeTheme> =
    LazyLock::new(|| MarkdownRecipeTheme {
        prose: Arc::new(|props| MarkdownProseRecipe.resolve_slots(props)),
        code_block: Arc::new(|props| CodeBlockRecipe.resolve_slots(props)),
        callout: Arc::new(|props| CalloutRecipe.resolve_slots(props)),
        input: Arc::new(|props| MarkdownInputRecipe.resolve_slots(props)),
    });

impl Default for MarkdownRecipeTheme {
    #[inline]
    fn default() -> Self {
        DEFAULT_MARKDOWN_RECIPE_THEME.clone()
    }
}

impl MarkdownRecipeTheme {
    /// Creates the default built-in [`MarkdownRecipeTheme`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl_markdown_recipe_theme_builders! {
    prose => (with_prose_recipe, extend_prose, MarkdownProseRecipeProps, MarkdownProseRecipeSlots, "prose"),
    code_block => (with_code_block_recipe, extend_code_block, CodeBlockRecipeProps, CodeBlockRecipeSlots, "code block"),
    callout => (with_callout_recipe, extend_callout, CalloutRecipeProps, CalloutRecipeSlots, "callout"),
    input => (with_input_recipe, extend_input, MarkdownInputRecipeProps, MarkdownInputRecipeSlots, "MarkdownInput"),
}

/// Provides a swappable [`MarkdownRecipeTheme`] to its descendant subtree.
#[component]
pub fn MarkdownThemeProvider(
    /// Theme recipe registry (static or reactive).
    #[prop(default)]
    theme: Prop<MarkdownRecipeTheme>,
    /// Subtree consuming the theme.
    children: AnyView,
) -> impl View {
    provide_reactive_theme_signal(theme);
    children
}

/// Reads the nearest enclosing [`MarkdownRecipeTheme`] (subscribing to updates from
/// [`MarkdownThemeProvider`]), falling back to [`MarkdownRecipeTheme::default`] when unmounted.
#[must_use]
pub fn use_markdown_recipe_theme() -> MarkdownRecipeTheme {
    try_use_context::<LocalSignal<MarkdownRecipeTheme>>()
        .map_or_else(MarkdownRecipeTheme::default, |sig| sig.get())
}

/// Returns the backing `LocalSignal<MarkdownRecipeTheme>` of the nearest
/// [`MarkdownThemeProvider`], if mounted.
#[must_use]
pub fn try_use_markdown_recipe_theme() -> Option<LocalSignal<MarkdownRecipeTheme>> {
    try_use_context::<LocalSignal<MarkdownRecipeTheme>>()
}

/// Ambient consumer slot overrides forwarded from [`crate::MarkdownView`] /
/// [`crate::StreamingMarkdownView`] down to descendant block/inline renderers.
#[derive(Clone)]
pub(crate) struct AmbientProseSlots(Rc<MarkdownProseSlots>);

pub(crate) fn provide_prose_slot_overrides(slots: MarkdownProseSlots) {
    provide_context(AmbientProseSlots(Rc::new(slots)));
}

pub(crate) fn try_use_prose_slot_overrides() -> Option<Rc<MarkdownProseSlots>> {
    try_use_context::<AmbientProseSlots>().map(|s| Rc::clone(&s.0))
}

/// Resolves prose recipe slots from the nearest [`MarkdownThemeProvider`] (or default recipe)
/// merged with any ambient [`MarkdownProseSlots`] overrides from an enclosing `MarkdownView`.
#[inline]
pub(crate) fn resolve_prose_slots(
    recipe_theme: Option<LocalSignal<MarkdownRecipeTheme>>,
    overrides: Option<&Rc<MarkdownProseSlots>>,
) -> MarkdownProseRecipeSlots {
    let props = MarkdownProseRecipeProps::default();
    let mut resolved = match recipe_theme {
        Some(sig) => sig.with(|rt| (rt.prose)(&props)),
        None => MarkdownProseRecipe.resolve_slots(&props),
    };
    if let Some(ov) = overrides {
        resolved.root = core::mem::take(&mut resolved.root).merge(ov.root.clone());
        resolved.heading = core::mem::take(&mut resolved.heading).merge(ov.heading.clone());
        resolved.paragraph = core::mem::take(&mut resolved.paragraph).merge(ov.paragraph.clone());
        resolved.blockquote = core::mem::take(&mut resolved.blockquote).merge(ov.blockquote.clone());
        resolved.blockquote_accent =
            core::mem::take(&mut resolved.blockquote_accent).merge(ov.blockquote_accent.clone());
        resolved.list = core::mem::take(&mut resolved.list).merge(ov.list.clone());
        resolved.list_item = core::mem::take(&mut resolved.list_item).merge(ov.list_item.clone());
        resolved.list_marker =
            core::mem::take(&mut resolved.list_marker).merge(ov.list_marker.clone());
        resolved.inline_code =
            core::mem::take(&mut resolved.inline_code).merge(ov.inline_code.clone());
        resolved.link = core::mem::take(&mut resolved.link).merge(ov.link.clone());
        resolved.thematic_break =
            core::mem::take(&mut resolved.thematic_break).merge(ov.thematic_break.clone());
        resolved.image = core::mem::take(&mut resolved.image).merge(ov.image.clone());
        resolved.math_block =
            core::mem::take(&mut resolved.math_block).merge(ov.math_block.clone());
    }
    resolved
}
