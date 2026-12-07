//! Zero-serialization `@media` / `@container` CSS compilation for [`MediaQuery`] visibility (`show_on`) and
//! table-generic `RowPatch` / `RowPatchView` responsive style overrides.

use std::fmt::Write as _;

use nativeview_abi::ColorScheme;
use nativeview_tables::media::{MediaPointer, MediaQuery};
pub use nativeview_tables::media::ConditionalTier;
use nativeview_tables::container::{
    ContainerQuery, ContainerRulesView, is_valid_container_name,
};
use nativeview_tables::tables::ResponsiveRulesView;
use nativeview_store::{NodeStore, RowPatchView};

use crate::css::{format_content_class_with, CssClassNaming};
pub use crate::patch_css::{write_container_rule_decls, write_row_patch_view_decls};

/// Formats [`ColorScheme`] as a CSS `prefers-color-scheme` keyword.
#[inline]
pub const fn color_scheme_as_css(scheme: ColorScheme) -> &'static str {
    match scheme {
        ColorScheme::Light => "light",
        ColorScheme::Dark => "dark",
    }
}

/// Formats the complementary CSS `prefers-color-scheme` keyword for De Morgan negation.
#[inline]
pub const fn color_scheme_negated_css(scheme: ColorScheme) -> &'static str {
    match scheme {
        ColorScheme::Light => "dark",
        ColorScheme::Dark => "light",
    }
}

/// Formats [`MediaPointer`] as a CSS `pointer` keyword.
#[inline]
pub const fn media_pointer_as_css(ptr: MediaPointer) -> &'static str {
    match ptr {
        MediaPointer::Fine => "fine",
        MediaPointer::Coarse => "coarse",
    }
}

/// Formats the complementary CSS `pointer` keyword for De Morgan negation.
#[inline]
pub const fn media_pointer_negated_css(ptr: MediaPointer) -> &'static str {
    match ptr {
        MediaPointer::Fine => "coarse",
        MediaPointer::Coarse => "fine",
    }
}

/// Writes one half-open CSS range clause, `({lower}px <= {feature} < {upper}px)` with either side
/// optional: the exact form of the native `min <= v < max + 1` evaluation shared by `@media` and
/// `@container` (no `.98px` dead zone at fractional sizes).
pub fn write_range_clause(out: &mut String, feature: &str, lower: Option<u32>, upper: Option<u32>) {
    out.push('(');
    if let Some(lower) = lower {
        let _ = write!(out, "{lower}px <= ");
    }
    out.push_str(feature);
    if let Some(upper) = upper {
        let _ = write!(out, " < {upper}px");
    }
    out.push(')');
}

/// Writes a deterministic, injection-free CSS `@media` condition for `query` into `out`.
pub fn write_media_css_condition(query: &MediaQuery, out: &mut String) -> bool {
    if !query.is_valid() || query.is_empty() {
        return false;
    }
    let mut first = true;
    let mut push_sep = |buf: &mut String| {
        if !first {
            buf.push_str(" and ");
        }
        first = false;
    };

    let (min, max) = (query.min_width_opt(), query.max_width_opt());
    if min.is_some() || max.is_some() {
        push_sep(out);
        write_range_clause(out, "width", min.map(u32::from), max.map(|m| u32::from(m) + 1));
    }
    if let Some(scheme) = query.color_scheme_opt() {
        push_sep(out);
        let _ = write!(out, "(prefers-color-scheme:{})", color_scheme_as_css(scheme));
    }
    if let Some(rm) = query.reduced_motion_opt() {
        push_sep(out);
        let kw = if rm { "reduce" } else { "no-preference" };
        let _ = write!(out, "(prefers-reduced-motion:{kw})");
    }
    if let Some(ptr) = query.pointer_opt() {
        push_sep(out);
        let _ = write!(out, "(pointer:{})", media_pointer_as_css(ptr));
    }
    !first
}

/// Emits exact complementary CSS `@media` conditions that hide a node whenever `query` does
/// NOT match (De Morgan negation: `!(A && B)` -> `[!A, !B]`).
pub fn write_negated_media_css_conditions(query: &MediaQuery, out: &mut Vec<String>) {
    if !query.is_valid() {
        out.push("all".to_owned());
        return;
    }
    let mut clause = |lower: Option<u32>, upper: Option<u32>| {
        let mut c = String::new();
        write_range_clause(&mut c, "width", lower, upper);
        out.push(c);
    };
    if let Some(min) = query.min_width_opt()
        && min > 0
    {
        clause(None, Some(u32::from(min)));
    }
    if let Some(max) = query.max_width_opt() {
        clause(Some(u32::from(max) + 1), None);
    }
    if let Some(scheme) = query.color_scheme_opt() {
        out.push(format!(
            "(prefers-color-scheme:{})",
            color_scheme_negated_css(scheme)
        ));
    }
    if let Some(rm) = query.reduced_motion_opt() {
        let kw = if rm { "no-preference" } else { "reduce" };
        out.push(format!("(prefers-reduced-motion:{kw})"));
    }
    if let Some(ptr) = query.pointer_opt() {
        out.push(format!("(pointer:{})", media_pointer_negated_css(ptr)));
    }
}

/// CSS formatting of [`ConditionalTier`]: its at-rule, its cascade layer, and its class prefix.
/// `@container` rules sit in `nv-cq`, declared after `nv-m`, so they beat `@media` exactly like
/// the native `base -> @media -> @container -> state` cascade (layer order, not sheet or source
/// order).
pub trait ConditionalTierCss: Copy {
    /// CSS at-rule keyword (`"@media"` or `"@container"`).
    fn at_rule(self) -> &'static str;
    /// Cascade layer name (`"nv-m"` or `"nv-cq"`).
    fn layer(self) -> &'static str;
    /// Debug/readable class prefix (e.g. `"nv-m-"` or `"nv-cq-"`).
    fn class_prefix(self) -> &'static str;
    /// Compact release class prefix.
    fn compact_class_prefix(self) -> &'static str;
    /// Returns the class prefix matching `naming`.
    fn class_prefix_for(self, naming: CssClassNaming) -> &'static str {
        match naming {
            CssClassNaming::Readable => self.class_prefix(),
            CssClassNaming::Compact => self.compact_class_prefix(),
        }
    }
}

impl ConditionalTierCss for ConditionalTier {
    #[inline]
    fn at_rule(self) -> &'static str {
        match self {
            Self::Media => "@media ",
            Self::Container => "@container ",
        }
    }

    #[inline]
    fn layer(self) -> &'static str {
        match self {
            Self::Media => "nv-m",
            Self::Container => "nv-cq",
        }
    }

    #[inline]
    fn class_prefix(self) -> &'static str {
        match self {
            Self::Media => "nv-m-",
            Self::Container => "nv-cq-",
        }
    }

    #[inline]
    fn compact_class_prefix(self) -> &'static str {
        match self {
            Self::Media => "_m",
            Self::Container => "_q",
        }
    }
}

/// A conditional rule predicate the Web backend can compile: its tier and its CSS condition.
pub trait CssConditionalQuery: Copy {
    /// Cascade tier (`ConditionalTier::Media` or `ConditionalTier::Container`).
    const TIER: ConditionalTier;
    /// Writes the deterministic, injection-free condition; `false` for invalid / empty queries.
    fn write_css_condition(&self, out: &mut String) -> bool;
}

impl CssConditionalQuery for MediaQuery {
    const TIER: ConditionalTier = ConditionalTier::Media;
    #[inline]
    fn write_css_condition(&self, out: &mut String) -> bool {
        write_media_css_condition(self, out)
    }
}

impl CssConditionalQuery for ContainerQuery {
    const TIER: ConditionalTier = ConditionalTier::Container;
    #[inline]
    fn write_css_condition(&self, out: &mut String) -> bool {
        write_container_css_condition(self, out)
    }
}

/// One compiled, content-addressed conditional rule
/// (`@media|@container <condition>{.<class_name>{<decls>}}`), with an optional ancestor attribute
/// fallback selector for `@container anchored(fallback: ...)` / side queries on browsers without
/// native CSS anchored container queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledConditionalRule {
    /// Conditional rule tier (`Media` or `Container`).
    pub tier: ConditionalTier,
    /// Content-addressed CSS class name.
    pub class_name: String,
    /// Serialized `@media` or `@container` predicate condition (may be empty for side-only fallback rules).
    pub condition: String,
    /// Optional ancestor attribute selector (e.g. `[data-nv-anchor-fallback="flip-block"]`).
    pub fallback_selector: Option<&'static str>,
    /// CSS declarations applied when the condition matches.
    pub decls: String,
}

impl CompiledConditionalRule {
    /// A rule whose class is content-addressed from `(tier, condition, decls)` using
    /// [`CssClassNaming::default`].
    pub fn new(tier: ConditionalTier, condition: String, decls: String) -> Self {
        Self::new_with(CssClassNaming::default(), tier, condition, decls)
    }

    /// A rule whose class is content-addressed from `(tier, condition, decls)` under `naming`.
    pub fn new_with(
        naming: CssClassNaming,
        tier: ConditionalTier,
        condition: String,
        decls: String,
    ) -> Self {
        Self::new_with_fallback(naming, tier, condition, None, decls)
    }

    /// Same as [`Self::new_with`], attaching an optional ancestor attribute fallback selector.
    pub fn new_with_fallback(
        naming: CssClassNaming,
        tier: ConditionalTier,
        condition: String,
        fallback_selector: Option<&'static str>,
        decls: String,
    ) -> Self {
        let fb_bytes = fallback_selector.map_or(&[][..], str::as_bytes);
        let class_name = format_content_class_with(
            naming,
            tier.class_prefix(),
            tier.compact_class_prefix(),
            &[condition.as_bytes(), &[0], fb_bytes, &[0], decls.as_bytes()],
        );
        Self {
            tier,
            class_name,
            condition,
            fallback_selector,
            decls,
        }
    }

    /// Appends `@media|@container {condition}{.{class_name}{decls}}` (and optional fallback
    /// ancestor attribute rule) into `out`.
    pub fn write_css_rule_into(&self, out: &mut String) {
        if !self.condition.is_empty() {
            out.push_str(self.tier.at_rule());
            out.push_str(&self.condition);
            out.push_str("{.");
            out.push_str(&self.class_name);
            out.push('{');
            out.push_str(&self.decls);
            out.push_str("}}");
        }
        if let Some(sel) = self.fallback_selector {
            out.push_str(sel);
            out.push_str(" .");
            out.push_str(&self.class_name);
            out.push('{');
            out.push_str(&self.decls);
            out.push('}');
        }
    }

    /// Formats the complete conditional rule string.
    pub fn to_css_rule(&self) -> String {
        let fb_len = self.fallback_selector.map_or(0, |s| s.len() + self.class_name.len() + self.decls.len() + 8);
        let mut out = String::with_capacity(
            self.condition.len() + self.class_name.len() + self.decls.len() + fb_len + 16,
        );
        self.write_css_rule_into(&mut out);
        out
    }
}

fn push_unique_media(out: &mut Vec<CompiledConditionalRule>, rule: CompiledConditionalRule) {
    if !out.iter().any(|existing| existing.class_name == rule.class_name) {
        out.push(rule);
    }
}

fn push_show_on_rules(
    show_on: Option<MediaQuery>,
    naming: CssClassNaming,
    out: &mut Vec<CompiledConditionalRule>,
) {
    if let Some(query) = show_on {
        let mut negated = Vec::new();
        write_negated_media_css_conditions(&query, &mut negated);
        const HIDE_DECL: &str = "display:none!important;";
        for condition in negated {
            push_unique_media(
                out,
                CompiledConditionalRule::new_with(
                    naming,
                    ConditionalTier::Media,
                    condition,
                    HIDE_DECL.to_owned(),
                ),
            );
        }
    }
}

/// Writes a deterministic CSS `@container` condition with an optional validated container name
/// (`{name} ({min} <= width < {max + 1}px)` and/or `anchored(fallback: ...)`).
pub fn write_named_container_css_condition(
    name: Option<&str>,
    query: &ContainerQuery,
    out: &mut String,
) -> bool {
    if !query.is_valid() {
        return false;
    }
    let start = out.len();
    if let Some(n) = name {
        if !is_valid_container_name(n) {
            return false;
        }
        out.push_str(n);
        out.push(' ');
    }
    let mut first = true;
    for (feature, min, max) in [
        ("width", query.min_width_opt(), query.max_width_opt()),
        ("height", query.min_height_opt(), query.max_height_opt()),
    ] {
        if min.is_none() && max.is_none() {
            continue;
        }
        if !first {
            out.push_str(" and ");
        }
        first = false;
        write_range_clause(out, feature, min.map(u32::from), max.map(|m| u32::from(m) + 1));
    }
    if let Some(fb) = query.anchored_fallback_opt() {
        let Some(clause) = fb.css_anchored_clause() else {
            out.truncate(start);
            return false;
        };
        if !first {
            out.push_str(" and ");
        }
        first = false;
        out.push_str(clause);
    }
    if first {
        out.truncate(start);
    }
    !first
}

/// Writes a deterministic CSS `@container` size condition for `query` in range syntax,
/// `({min} <= width < {max + 1}px)`: exactly the native half-open `ContainerQuery::matches` for
/// every real width (no `.98px` gap between `max` and `max + 1`).
pub fn write_container_css_condition(query: &ContainerQuery, out: &mut String) -> bool {
    write_named_container_css_condition(None, query, out)
}

/// Compiles conditional `(query, patch)` rules into content-addressed rules of `Q`'s tier.
/// `omit_display` drops `display` declarations (an `@container` rule on a `contents` node).
fn compile_conditional_rules<'a, Q: CssConditionalQuery>(
    rules: impl Iterator<Item = (Q, RowPatchView<'a>)>,
    store: Option<&NodeStore>,
    omit_display: bool,
    naming: CssClassNaming,
    out: &mut Vec<CompiledConditionalRule>,
) {
    for (query, patch) in rules {
        if patch.is_empty() {
            continue;
        }
        let mut condition = String::new();
        if !query.write_css_condition(&mut condition) {
            continue;
        }
        let mut decls = String::new();
        write_container_rule_decls(patch, store, omit_display, &mut decls);
        if decls.is_empty() {
            continue;
        }
        push_unique_media(
            out,
            CompiledConditionalRule::new_with(naming, Q::TIER, condition, decls),
        );
    }
}

/// Compiles a zero-copy [`ContainerRulesView`] into content-addressed `@container` rules under
/// `naming`. On a node whose own `display` is `contents`, `display` declarations are dropped.
pub fn compile_node_container_rules_view_with(
    rules: ContainerRulesView<'_>,
    store: Option<&NodeStore>,
    node_is_contents: bool,
    naming: CssClassNaming,
    out: &mut Vec<CompiledConditionalRule>,
) {
    for rule in rules.iter_named() {
        if rule.patch.is_empty() || !rule.query.is_valid() {
            continue;
        }
        let mut condition = String::new();
        let name = rule.name.as_ref().map(|b| b.as_str());
        let has_native_cond = write_named_container_css_condition(name, &rule.query, &mut condition);
        let fallback_selector = rule
            .query
            .anchored_fallback_opt()
            .filter(|_| !rule.query.queries_size())
            .and_then(|fb| fb.fallback_attr_selector());
        if !has_native_cond && fallback_selector.is_none() {
            continue;
        }
        let mut decls = String::new();
        write_container_rule_decls(rule.patch, store, node_is_contents, &mut decls);
        if decls.is_empty() {
            continue;
        }
        push_unique_media(
            out,
            CompiledConditionalRule::new_with_fallback(
                naming,
                ConditionalTier::Container,
                condition,
                fallback_selector,
                decls,
            ),
        );
    }
}

/// Compiles a zero-copy [`ContainerRulesView`] into content-addressed `@container` rules using
/// [`CssClassNaming::default`].
pub fn compile_node_container_rules_view(
    rules: ContainerRulesView<'_>,
    store: Option<&NodeStore>,
    node_is_contents: bool,
    out: &mut Vec<CompiledConditionalRule>,
) {
    compile_node_container_rules_view_with(
        rules,
        store,
        node_is_contents,
        CssClassNaming::default(),
        out,
    );
}

/// Compiles `show_on` + a zero-copy [`ResponsiveRulesView`] into content-addressed CSS rules
/// under `naming`.
pub fn compile_node_media_rules_view_with(
    show_on: Option<MediaQuery>,
    rules: ResponsiveRulesView<'_>,
    store: Option<&NodeStore>,
    naming: CssClassNaming,
    out: &mut Vec<CompiledConditionalRule>,
) {
    push_show_on_rules(show_on, naming, out);
    compile_conditional_rules(rules.iter(), store, false, naming, out);
}

/// Compiles `show_on` + a zero-copy [`ResponsiveRulesView`] into content-addressed CSS rules
/// using [`CssClassNaming::default`].
pub fn compile_node_media_rules_view(
    show_on: Option<MediaQuery>,
    rules: ResponsiveRulesView<'_>,
    store: Option<&NodeStore>,
    out: &mut Vec<CompiledConditionalRule>,
) {
    compile_node_media_rules_view_with(show_on, rules, store, CssClassNaming::default(), out);
}

