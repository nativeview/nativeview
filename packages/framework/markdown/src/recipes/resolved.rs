//! Per-instance recipe slot resolution.
//!
//! Every Markdown component resolves its slot recipe (merged with consumer slot overrides) once:
//! statically when no [`super::MarkdownThemeProvider`] is mounted, or as one memo over the
//! provider's theme signal otherwise. Descendant nodes only clone the slot they style, so a
//! document with `N` prose nodes never re-runs a recipe resolver `N` times.

use std::rc::Rc;

use nativeview_mdx::CalloutKind;
use nativeview_reactive::{CopyProp, LocalSignal, Memo, provide_context, try_use_context};
use nativeview_style::StyleSpec;
use nativeview_view::Prop;

use super::{
    CalloutRecipeProps, CalloutRecipeSlots, CodeBlockRecipeProps, CodeBlockRecipeSlots,
    MarkdownProseRecipeProps, MarkdownProseRecipeSlots, MarkdownRecipeTheme,
    try_use_markdown_recipe_theme,
};

/// Layers every listed consumer slot override on top of the resolved recipe slot.
macro_rules! merge_slots {
    ($dst:expr, $ov:expr; $($slot:ident),+ $(,)?) => {
        $( $dst.$slot = core::mem::take(&mut $dst.$slot).merge($ov.$slot.clone()); )+
    };
}

/// `Rc` pointer-identity wrapper letting a [`Memo`] hold slot bundles (`StyleSpec` has no
/// `PartialEq`); every recomputation yields a fresh bundle, so dependents always update.
pub(crate) struct Shared<S>(Rc<S>);

impl<S> PartialEq for Shared<S> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Recipe slots resolved once per component instance.
pub(crate) enum Resolved<S: 'static> {
    /// No `MarkdownThemeProvider`: resolved once against the default recipes.
    Static(Rc<S>),
    /// Memoized over the nearest provider's theme signal.
    Reactive(Memo<Shared<S>>),
}

impl<S: 'static> Clone for Resolved<S> {
    fn clone(&self) -> Self {
        match self {
            Self::Static(s) => Self::Static(Rc::clone(s)),
            Self::Reactive(m) => Self::Reactive(*m),
        }
    }
}

impl<S: 'static> Resolved<S> {
    /// Resolves `resolve` against `theme` (or the default recipes when `None`).
    pub(crate) fn new(
        theme: Option<LocalSignal<MarkdownRecipeTheme>>,
        resolve: impl Fn(&MarkdownRecipeTheme) -> S + 'static,
    ) -> Self {
        match theme {
            None => Self::Static(Rc::new(resolve(&MarkdownRecipeTheme::default()))),
            Some(sig) => Self::Reactive(Memo::new(move || Shared(Rc::new(sig.with(&resolve))))),
        }
    }

    /// Reads the current bundle (subscribing when reactive).
    pub(crate) fn with<R>(&self, f: impl FnOnce(&S) -> R) -> R {
        match self {
            Self::Static(s) => f(s),
            Self::Reactive(m) => m.with(|s| f(&s.0)),
        }
    }

    /// One slot as a `class` prop: a mount-time constant when static, else a memo read.
    pub(crate) fn class(&self, pick: impl Fn(&S) -> &StyleSpec + 'static) -> Prop<StyleSpec> {
        match self {
            Self::Static(s) => Prop::Static(pick(s).clone()),
            Self::Reactive(m) => {
                let m = *m;
                Prop::Derived(Box::new(move || m.with(|s| pick(&s.0).clone())))
            }
        }
    }

    /// One slot with a consumer `class` prop layered on top.
    pub(crate) fn class_with(
        &self,
        pick: impl Fn(&S) -> &StyleSpec + 'static,
        extra: CopyProp<StyleSpec>,
    ) -> Prop<StyleSpec> {
        match self {
            Self::Static(s) if !extra.is_reactive() => {
                Prop::Static(pick(s).clone().merge(extra.get()))
            }
            _ => {
                let this = self.clone();
                Prop::Derived(Box::new(move || {
                    this.with(|s| pick(s).clone()).merge(extra.get())
                }))
            }
        }
    }
}

/// Resolved prose slots plus the variant-specific slots (`major_heading`, `themed_image`).
pub(crate) struct ProseStyles {
    pub(crate) slots: MarkdownProseRecipeSlots,
    /// `heading` slot of `H1` / `H2`.
    pub(crate) major_heading: StyleSpec,
    /// `image` slot of appearance-reactive (dark/light) images.
    pub(crate) themed_image: StyleSpec,
}

fn resolve_prose(rt: &MarkdownRecipeTheme, ov: Option<&MarkdownProseRecipeSlots>) -> ProseStyles {
    let props = MarkdownProseRecipeProps::default();
    let mut slots = (rt.prose)(&props);
    let mut major_heading = (rt.prose)(&props.clone().major_heading(true)).heading;
    let mut themed_image = (rt.prose)(&props.themed_image(true)).image;
    if let Some(ov) = ov {
        merge_slots!(slots, ov; root, heading, paragraph, blockquote, blockquote_accent, list,
            list_item, list_marker, inline_code, link, thematic_break, image, math_block);
        major_heading = major_heading.merge(ov.heading.clone());
        themed_image = themed_image.merge(ov.image.clone());
    }
    ProseStyles {
        slots,
        major_heading,
        themed_image,
    }
}

/// Prose recipe context shared by every block and inline renderer of one Markdown document.
#[derive(Clone)]
pub(crate) struct ProseCx {
    theme: Option<LocalSignal<MarkdownRecipeTheme>>,
    overrides: Option<Rc<MarkdownProseRecipeSlots>>,
    styles: Resolved<ProseStyles>,
}

impl ProseCx {
    fn new(
        theme: Option<LocalSignal<MarkdownRecipeTheme>>,
        overrides: Option<Rc<MarkdownProseRecipeSlots>>,
    ) -> Self {
        let ov = overrides.clone();
        Self {
            theme,
            overrides,
            styles: Resolved::new(theme, move |rt| resolve_prose(rt, ov.as_deref())),
        }
    }

    /// Resolves the document's prose slots once (with consumer `overrides`) and provides them to
    /// every descendant renderer. Called by `MarkdownView` / `StreamingMarkdownView`.
    #[cfg(feature = "compile")]
    pub(crate) fn provide(overrides: MarkdownProseRecipeSlots) -> Self {
        let cx = Self::new(try_use_markdown_recipe_theme(), Some(Rc::new(overrides)));
        provide_context(cx.clone());
        cx
    }

    /// One prose slot as a `class` prop.
    pub(crate) fn class(
        &self,
        pick: impl Fn(&ProseStyles) -> &StyleSpec + 'static,
    ) -> Prop<StyleSpec> {
        self.styles.class(pick)
    }

    /// One prose slot with a consumer `class` prop layered on top.
    #[cfg(feature = "compile")]
    pub(crate) fn class_with(
        &self,
        pick: impl Fn(&ProseStyles) -> &StyleSpec + 'static,
        extra: CopyProp<StyleSpec>,
    ) -> Prop<StyleSpec> {
        self.styles.class_with(pick, extra)
    }

    /// Reads the current prose styles.
    pub(crate) fn with<R>(&self, f: impl FnOnce(&ProseStyles) -> R) -> R {
        self.styles.with(f)
    }
}

/// The nearest prose context, re-resolved (keeping its slot overrides) only when a nested
/// `MarkdownThemeProvider` swapped the theme; standalone `BlocksView` / `InlinesView` resolve and
/// provide one for their subtree.
pub(crate) fn use_prose_cx() -> ProseCx {
    let theme = try_use_markdown_recipe_theme();
    match try_use_context::<ProseCx>() {
        Some(cx) if cx.theme == theme => cx,
        outer => {
            let cx = ProseCx::new(theme, outer.and_then(|c| c.overrides));
            provide_context(cx.clone());
            cx
        }
    }
}

/// Resolved code-block slots plus the state-variant slots.
pub(crate) struct CodeStyles {
    pub(crate) slots: CodeBlockRecipeSlots,
    /// `copy_button` / `copy_label` while the code is marked copied.
    pub(crate) copied_button: StyleSpec,
    pub(crate) copied_label: StyleSpec,
    /// `line` / `line_marker` of highlighted lines.
    pub(crate) highlighted_line: StyleSpec,
    pub(crate) highlighted_marker: StyleSpec,
}

/// Resolves one code block's slots (merged with consumer `ov`) once.
pub(crate) fn code_block_styles(ov: CodeBlockRecipeSlots) -> Resolved<CodeStyles> {
    Resolved::new(try_use_markdown_recipe_theme(), move |rt| {
        let props = CodeBlockRecipeProps::default();
        let mut slots = (rt.code_block)(&props);
        let copied = (rt.code_block)(&props.clone().copied(true));
        let highlighted = (rt.code_block)(&props.highlighted(true));
        merge_slots!(slots, ov; root, header, title, lang_badge, copy_button, copy_label, body,
            line, line_marker, line_number);
        CodeStyles {
            slots,
            copied_button: copied.copy_button.merge(ov.copy_button.clone()),
            copied_label: copied.copy_label.merge(ov.copy_label.clone()),
            highlighted_line: highlighted.line.merge(ov.line.clone()),
            highlighted_marker: highlighted.line_marker.merge(ov.line_marker.clone()),
        }
    })
}

/// Resolves one callout's slots (merged with consumer `ov`) once.
pub(crate) fn callout_styles(
    kind: CalloutKind,
    ov: CalloutRecipeSlots,
) -> Resolved<CalloutRecipeSlots> {
    Resolved::new(try_use_markdown_recipe_theme(), move |rt| {
        let mut slots = (rt.callout)(&CalloutRecipeProps { kind });
        merge_slots!(slots, ov; root, accent, header, icon_badge, title, body);
        slots
    })
}
