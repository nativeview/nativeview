//! Compile-time multi-part `recipe!` definitions and swappable [`MarkdownRecipeTheme`] subtree
//! context for `nativeview-markdown` components.
//!
//! All utility strings are parsed at Rust compile time (`[INV:zero-runtime-class-parsing]`).

mod resolved;

use std::fmt;
use std::sync::{Arc, LazyLock};

use nativeview_reactive::{try_use_context, LocalSignal};
use nativeview_style::{recipe, SlotRecipe};
use nativeview_ui::recipes::provide_reactive_theme_signal;
use nativeview_view::{component, AnyView, Prop, View};

pub(crate) use resolved::{
    callout_styles, code_block_styles, use_prose_cx, CodeStyles, ProseCx, ProseStyles,
};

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
            heading: "flex flex-col w-full gap-1.5 py-1",
            paragraph: "w-full min-w-0",
            blockquote: "flex flex-row w-full min-w-0 gap-3 px-3.5 py-2.5 rounded-md bg-surface border border-border",
            blockquote_accent: "w-[3px] shrink-0 rounded-[2px] bg-info-text",
            list: "flex flex-col w-full gap-2 pl-6 pr-1",
            list_item: "flex flex-row w-full items-start gap-2.5",
            list_marker: "font-semibold",
            inline_code: "px-[4px] py-[1.5px] rounded-[4px] bg-subtle border-0",
            link: "rounded-[3px] underline",
            thematic_break: "w-full my-1.5",
            image: "max-w-full rounded-lg border border-border",
            math_block: "flex flex-row w-full min-w-0 items-center px-3.5 py-2.5 rounded-lg bg-surface border border-border",
        },
        variants: {
            major_heading: bool {
                true => {
                    heading: "py-2.5",
                },
            },
            themed_image: bool {
                true => {
                    image: "border-0 rounded-none",
                },
            },
        },
        default_variants: {
            major_heading: false,
            themed_image: false,
        },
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
            root: "relative flex flex-col w-full min-w-0 overflow-hidden rounded-lg border border-border bg-sunken",
            header: "flex flex-row w-full items-center justify-between px-3 py-2 bg-surface",
            title: "font-semibold text-foreground",
            lang_badge: "px-1.5 py-[2px] rounded-sm bg-subtle border border-border",
            copy_button: "w-7 h-7 flex flex-row items-center justify-center rounded-[6px] border bg-surface border-border cursor-pointer hover:bg-accent active:bg-accent/80 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            copy_label: "font-semibold text-muted-foreground",
            body: "flex flex-col w-full min-w-0 p-4",
            line: "flex flex-row w-full items-center px-0 py-0 gap-3",
            line_marker: "w-[2px] h-4 shrink-0 rounded-[1px] bg-transparent",
            line_number: "shrink-0 text-right text-muted-foreground",
        },
        variants: {
            copied: bool {
                true => {
                    copy_button: "bg-accent border-accent-border",
                    copy_label: "text-accent-foreground",
                },
            },
            highlighted: bool {
                true => {
                    line: "bg-accent",
                    line_marker: "bg-accent-foreground",
                },
            },
        },
        default_variants: {
            copied: false,
            highlighted: false,
        },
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
            root: "flex flex-row w-full gap-3 p-3.5 rounded-lg border",
            accent: "w-[3px] shrink-0 rounded-[2px]",
            header: "flex flex-row items-center gap-2",
            icon_badge: "px-1.5 py-[1px] rounded-sm border",
            title: "font-semibold",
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
                    root: "bg-accent border-accent-border",
                    accent: "bg-accent-border",
                    icon_badge: "border-accent-border",
                    title: "text-accent-foreground",
                },
            },
        },
        default_variants: {
            kind: Info,
        },
    }
}

#[cfg(feature = "compile")]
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
            root: "flex flex-col w-full min-w-0 overflow-hidden rounded-md border border-border bg-surface",
            toolbar: "flex flex-row flex-wrap w-full items-center justify-between gap-1.5 px-2 py-1.5 bg-subtle",
            toolbar_group: "flex flex-row flex-wrap items-center gap-1",
            mode_group: "flex flex-row items-center gap-1",
            editor_pane: "flex flex-col flex-1 w-full min-w-0",
            preview_pane: "flex-1 w-full min-w-0 p-2.5 bg-surface",
            mentions_bar: "flex flex-col w-full gap-0.5 p-1 bg-popover border border-border rounded-sm",
            mention_option: "flex flex-row items-center min-w-0 px-2 py-1 rounded-sm border border-transparent text-sm text-foreground cursor-pointer",
            status_bar: "flex flex-row items-center justify-end w-full gap-3 px-2 py-1 bg-subtle text-xs text-muted-foreground",
        },
        variants: {
            mode: crate::editor::MarkdownInputMode {
                Write => {},
                Preview => {},
                Split => {},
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
#[cfg(feature = "compile")]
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
    #[cfg(feature = "compile")]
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
        #[cfg(feature = "compile")]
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
}

#[cfg(feature = "compile")]
impl_markdown_recipe_theme_builders! {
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
