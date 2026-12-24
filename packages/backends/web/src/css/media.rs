//! Zero-serialization `@media` / `@container` CSS compilation for [`MediaQuery`] visibility (`show_on`) and
//! table-generic `RowPatch` / `RowPatchView` responsive style overrides.

use std::fmt::Write as _;

use nativeview_abi::ColorScheme;
use nativeview_tables::media::{MediaContrast, MediaOrientation, MediaPointer, MediaQuery};
pub use nativeview_tables::media::ConditionalTier;
use nativeview_tables::container::{
    AnchoredFallbackQuery, ContainerQuery, is_valid_container_name,
};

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

/// Writes a deterministic, injection-free single CSS `@media` condition for `query` into `out`.
///
/// Returns `false` for invalid/empty queries, or when `is_not_print()` is combined with other
/// feature clauses (CSS Media Queries Level 4 requires nested `@media not print{@media ...}`
/// — use [`write_with_media_wrappers`] for full conjunction emission).
pub fn write_media_css_condition(query: &MediaQuery, out: &mut String) -> bool {
    if !query.is_valid() || query.is_empty() {
        return false;
    }
    let start = out.len();
    let mut first = true;
    let mut push_sep = |buf: &mut String| {
        if !first {
            buf.push_str(" and ");
        }
        first = false;
    };

    if query.is_print() {
        push_sep(out);
        out.push_str("print");
    } else if query.is_not_print() {
        let feat_start = out.len();
        let mut feat_first = true;
        write_media_feature_clauses(query, &mut feat_first, out);
        out.truncate(feat_start);
        if !feat_first {
            // `not print` combined with feature clauses cannot be flattened into one `@media`
            // prelude without changing semantics; callers must nest via `write_with_media_wrappers`.
            return false;
        }
        out.push_str("not print");
        return true;
    }
    write_media_feature_clauses(query, &mut first, out);
    if first {
        out.truncate(start);
        return false;
    }
    true
}

/// Emits the outer `@media` wrapper(s) around `write_body`, conjoining `(hover:hover)` when
/// `wrap_hover` is set and nesting `@media not print{...}` cleanly whenever `is_not_print()` is
/// present (single source of truth for `not print` conjunction formatting).
pub(crate) fn write_with_media_wrappers(
    media: Option<MediaQuery>,
    wrap_hover: bool,
    out: &mut String,
    mut write_body: impl FnMut(&mut String),
) {
    let media = media.filter(|q| q.is_valid() && !q.is_empty());
    let mut not_print_outer = false;
    let mut cond = String::new();
    let mut first = true;

    if let Some(q) = media {
        if q.is_print() {
            cond.push_str("print");
            first = false;
        } else if q.is_not_print() {
            not_print_outer = true;
        }
        write_media_feature_clauses(&q, &mut first, &mut cond);
    }
    if wrap_hover {
        if !first {
            cond.push_str(" and ");
        }
        cond.push_str("(hover:hover)");
        first = false;
    }

    if not_print_outer {
        out.push_str("@media not print{");
    }
    if !first {
        let _ = write!(out, "@media {cond}{{");
    }
    write_body(out);
    if !first {
        out.push('}');
    }
    if not_print_outer {
        out.push('}');
    }
}

/// Appends the non-`not print` media feature clauses of `query` to `out`, joining with `" and "`
/// according to `first`.
pub(crate) fn write_media_feature_clauses(
    query: &MediaQuery,
    first: &mut bool,
    out: &mut String,
) {
    let mut push_sep = |buf: &mut String| {
        if !*first {
            buf.push_str(" and ");
        }
        *first = false;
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
    if let Some(ori) = query.orientation_opt() {
        push_sep(out);
        let kw = match ori {
            MediaOrientation::Portrait => "portrait",
            MediaOrientation::Landscape => "landscape",
        };
        let _ = write!(out, "(orientation:{kw})");
    }
    if let Some(c) = query.contrast_opt() {
        push_sep(out);
        let kw = match c {
            MediaContrast::More => "more",
            MediaContrast::Less => "less",
            MediaContrast::Custom => "custom",
        };
        let _ = write!(out, "(prefers-contrast:{kw})");
    }
    if let Some(fc) = query.forced_colors_opt() {
        push_sep(out);
        let kw = if fc { "active" } else { "none" };
        let _ = write!(out, "(forced-colors:{kw})");
    }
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
    if query.is_print() {
        out.push("not print".to_owned());
    } else if query.is_not_print() {
        out.push("print".to_owned());
    }
    if let Some(ori) = query.orientation_opt() {
        let kw = match ori {
            MediaOrientation::Portrait => "landscape",
            MediaOrientation::Landscape => "portrait",
        };
        out.push(format!("(orientation:{kw})"));
    }
    if let Some(c) = query.contrast_opt() {
        let kw = match c {
            MediaContrast::More => "more",
            MediaContrast::Less => "less",
            MediaContrast::Custom => "custom",
        };
        out.push(format!("not (prefers-contrast:{kw})"));
    }
    if let Some(fc) = query.forced_colors_opt() {
        let kw = if fc { "none" } else { "active" };
        out.push(format!("(forced-colors:{kw})"));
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

/// Native CSS `@container anchored(...)` clause when directly representable in CSS Anchor
/// Positioning Level 2 (`None` for `Side*` predicates, which lower to `[data-nv-anchor-side]`).
#[inline]
pub const fn css_anchored_fallback_clause(query: AnchoredFallbackQuery) -> Option<&'static str> {
    match query {
        AnchoredFallbackQuery::None => Some("anchored(fallback: none)"),
        AnchoredFallbackQuery::Any => Some("anchored(fallback)"),
        AnchoredFallbackQuery::FlipBlock => Some("anchored(fallback: flip-block)"),
        AnchoredFallbackQuery::FlipInline => Some("anchored(fallback: flip-inline)"),
        AnchoredFallbackQuery::FlipBoth => Some("anchored(fallback: flip-block flip-inline)"),
        AnchoredFallbackQuery::SideTop
        | AnchoredFallbackQuery::SideBottom
        | AnchoredFallbackQuery::SideLeft
        | AnchoredFallbackQuery::SideRight => None,
    }
}

/// Fallback DOM ancestor attribute selector (`[data-nv-anchor-fallback=...]` or
/// `[data-nv-anchor-side=...]`) used by the JS fallback path and for `Side*` queries.
#[inline]
pub const fn anchored_fallback_attr_selector(query: AnchoredFallbackQuery) -> &'static str {
    match query {
        AnchoredFallbackQuery::None => "[data-nv-anchor-fallback=\"none\"]",
        AnchoredFallbackQuery::Any => {
            "[data-nv-anchor-fallback]:not([data-nv-anchor-fallback=\"none\"])"
        }
        AnchoredFallbackQuery::FlipBlock => "[data-nv-anchor-fallback=\"flip-block\"]",
        AnchoredFallbackQuery::FlipInline => "[data-nv-anchor-fallback=\"flip-inline\"]",
        AnchoredFallbackQuery::FlipBoth => "[data-nv-anchor-fallback=\"flip-both\"]",
        AnchoredFallbackQuery::SideTop => "[data-nv-anchor-side=\"top\"]",
        AnchoredFallbackQuery::SideBottom => "[data-nv-anchor-side=\"bottom\"]",
        AnchoredFallbackQuery::SideLeft => "[data-nv-anchor-side=\"left\"]",
        AnchoredFallbackQuery::SideRight => "[data-nv-anchor-side=\"right\"]",
    }
}

/// One compiled, content-addressed conditional rule
/// (`@media|@container <condition>{.<class_name>{<decls>}}`), with an optional `@scope`-isolated
/// ancestor attribute fallback for `@container anchored(fallback: ...)` / `Side*` queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledConditionalRule {
    /// Conditional rule tier (`Media` or `Container`).
    pub tier: ConditionalTier,
    /// Content-addressed CSS class name.
    pub class_name: String,
    /// Serialized `@media` or `@container` predicate condition (may be empty for `Side*`-only rules).
    pub condition: String,
    /// Optional anchored-fallback predicate for `@scope`-isolated attribute fallback emission.
    pub fallback_query: Option<AnchoredFallbackQuery>,
    /// Optional `@container <name> (<size>)` wrapper around the fallback `@scope` block.
    pub fallback_size_condition: String,
    /// CSS declarations applied when the condition matches.
    pub decls: String,
}

impl CompiledConditionalRule {
    /// Constructs a plain conditional rule with an already-computed `class_name`.
    pub fn with_class_name(
        tier: ConditionalTier,
        class_name: String,
        condition: String,
        decls: String,
    ) -> Self {
        Self {
            tier,
            class_name,
            condition,
            fallback_query: None,
            fallback_size_condition: String::new(),
            decls,
        }
    }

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
        Self::new_with_fallback(naming, tier, condition, None, String::new(), decls)
    }

    /// Same as [`Self::new_with`], attaching an optional `@scope`-isolated ancestor attribute
    /// fallback (and optional combined `@container` size condition).
    pub fn new_with_fallback(
        naming: CssClassNaming,
        tier: ConditionalTier,
        condition: String,
        fallback_query: Option<AnchoredFallbackQuery>,
        fallback_size_condition: String,
        decls: String,
    ) -> Self {
        let fb_tag = [fallback_query.map_or(0u8, |q| q as u8)];
        let class_name = format_content_class_with(
            naming,
            tier.class_prefix(),
            tier.compact_class_prefix(),
            &[
                condition.as_bytes(),
                &[0],
                &fb_tag,
                &[0],
                fallback_size_condition.as_bytes(),
                &[0],
                decls.as_bytes(),
            ],
        );
        Self {
            tier,
            class_name,
            condition,
            fallback_query,
            fallback_size_condition,
            decls,
        }
    }

    /// Appends `@media|@container {condition}{.{class_name}{decls}}` (and optional `@scope`-isolated
    /// fallback ancestor attribute rule) into `out`.
    pub fn write_css_rule_into(&self, out: &mut String) {
        if !self.condition.is_empty() {
            let _ = write!(out, "{}{}{{.{}{{{}}}}}", self.tier.at_rule(), self.condition, self.class_name, self.decls);
        }
        if let Some(fbq) = self.fallback_query {
            let is_side = fbq.is_side_query();
            let sel = anchored_fallback_attr_selector(fbq);
            let limit = if is_side { "[data-nv-anchor-side],[data-nv-anchor-fallback]" } else { "[data-nv-anchor-fallback]" };
            if !is_side { out.push_str("@supports not (container-type: anchored){"); }
            if !self.fallback_size_condition.is_empty() {
                let _ = write!(out, "@container {}{{", self.fallback_size_condition);
            }
            let _ = write!(out, "@scope ({sel}) to ({limit}){{:scope .{}{{{}}}}}", self.class_name, self.decls);
            if !self.fallback_size_condition.is_empty() { out.push('}'); }
            if !is_side { out.push('}'); }
        }
    }

    /// Formats the complete conditional rule string.
    pub fn to_css_rule(&self) -> String {
        let fb_len = self.fallback_query.map_or(0, |_| {
            self.fallback_size_condition.len() + self.class_name.len() + self.decls.len() + 192
        });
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

pub(crate) fn push_show_on_rules(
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

/// Writes only the `{name} ({size})` portion of a [`ContainerQuery`] (ignoring `anchored_fallback`).
pub(crate) fn write_named_container_size_condition(
    name: Option<&str>,
    query: &ContainerQuery,
    out: &mut String,
) -> bool {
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
    if first {
        out.truncate(start);
    }
    !first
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
    let has_size = write_named_container_size_condition(name, query, out);
    let mut has_any = has_size;
    if let Some(fb) = query.anchored_fallback_opt() {
        let Some(clause) = css_anchored_fallback_clause(fb) else {
            out.truncate(start);
            return false;
        };
        if has_any {
            out.push_str(" and ");
        } else if let Some(n) = name {
            if !is_valid_container_name(n) {
                out.truncate(start);
                return false;
            }
            out.push_str(n);
            out.push(' ');
        }
        has_any = true;
        out.push_str(clause);
    }
    if !has_any {
        out.truncate(start);
    }
    has_any
}

/// Writes a deterministic CSS `@container` size condition for `query` in range syntax,
/// `({min} <= width < {max + 1}px)`: exactly the native half-open `ContainerQuery::matches` for
/// every real width (no `.98px` gap between `max` and `max + 1`).
pub fn write_container_css_condition(query: &ContainerQuery, out: &mut String) -> bool {
    write_named_container_css_condition(None, query, out)
}

