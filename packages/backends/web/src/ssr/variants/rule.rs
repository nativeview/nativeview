//! One rule of a node apart from its class and its declarations, so that the same rule of another
//! render can be found and written again for other elements.

use nativeview_tables::rules::LAYER_NAMES;

use super::declarations::unquoted;
use crate::css::media::ConditionalTier;
use crate::stylesheet::{ResolvedNodeStyle, is_wrapped_rule};

/// Everything of a rule but its class and its declarations: the layer, the conditions, the states
/// and the weight.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct RuleShape {
    /// Index into [`LAYER_NAMES`], or `None` for the base layer.
    pub(super) layer: Option<u8>,
    /// How often the selector names its class.
    pub(super) weight: usize,
    /// Usually one. A rule for a flipped overlay has a second one for browsers without
    /// `container-type: anchored`.
    blocks: Vec<Block>,
    /// The closing braces after the last block.
    tail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Block {
    /// The at-rules before the selector.
    before: String,
    /// The selector, split where the class stands.
    selector: Vec<String>,
}

impl RuleShape {
    /// The shape of `.class{...}`.
    pub(super) fn bare(layer: Option<u8>) -> Self {
        let selector = vec![String::new(); 2];
        Self { layer, weight: 1, blocks: vec![Block { before: String::new(), selector }], tail: String::new() }
    }

    pub(super) fn is_bare(&self) -> bool {
        let [block] = self.blocks.as_slice() else { return false };
        self.weight == 1
            && self.tail.is_empty()
            && block.before.is_empty()
            && block.selector.iter().all(String::is_empty)
    }

    /// Takes `css` apart around `class`. Returns the declarations too, or `None` if there is no
    /// rule for the class.
    fn parse(layer: Option<u8>, class: &str, css: &str) -> Option<(Self, String)> {
        let name = format!(".{class}");
        let first = css.find(&name)?;
        let weight = css.as_bytes()[first..].chunks(name.len()).take_while(|c| *c == name.as_bytes()).count();
        let token = name.repeat(weight);
        let (mut blocks, mut declarations, mut rest) = (Vec::new(), None, css);
        while let Some(at) = rest.find(&token) {
            let start = unquoted(&rest[..at]).filter(|(_, b)| matches!(b, b'{' | b'}')).last().map_or(0, |(i, _)| i + 1);
            let (mut open, mut depth, mut close) = (None, 0usize, rest.len());
            // Strings are whole from the start of the selector on.
            for (i, byte) in unquoted(&rest[start..]) {
                match byte {
                    b'{' => {
                        open.get_or_insert(start + i);
                        depth += 1;
                    }
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            close = start + i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let open = open?;
            blocks.push(Block {
                before: rest[..start].to_owned(),
                selector: rest[start..open].split(token.as_str()).map(str::to_owned).collect(),
            });
            let body = rest.get(open + 1..close)?;
            debug_assert!(declarations.as_ref().is_none_or(|d| d == body), "one rule, one set of declarations: {css}");
            declarations.get_or_insert_with(|| body.to_owned());
            rest = rest.get(close + 1..)?;
        }
        Some((Self { layer, weight, blocks, tail: rest.to_owned() }, declarations?))
    }

    pub(super) fn layer_name(&self) -> &'static str {
        self.layer.map_or("nv-base", |rank| LAYER_NAMES[usize::from(rank)])
    }

    /// The at-rules around the only block, which the next rule can share.
    pub(super) fn wrapper(&self) -> Option<(&str, &str)> {
        let [block] = self.blocks.as_slice() else { return None };
        Some((&block.before, &self.tail))
    }

    /// Writes the rule for `targets` below `root`, without its [`Self::wrapper`]. A target weighs
    /// [`Self::weight`] classes, and `root` at most an element.
    pub(super) fn write(&self, root: &str, targets: &[&str], declarations: &str, out: &mut String) {
        let wrapped = self.wrapper().is_some();
        for block in &self.blocks {
            if !wrapped {
                out.push_str(&block.before);
            }
            for (i, target) in targets.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                // `:root` is the element of the root itself.
                let below = if target.starts_with(":root") { "" } else { " " };
                for (at, part) in block.selector.iter().enumerate() {
                    if at == 1 && block.selector[0].is_empty() {
                        out.extend([root, below, target]);
                    } else if at > 0 {
                        out.extend([":is(", root, below, target, ")"]);
                    }
                    out.push_str(part);
                }
            }
            out.extend(["{", declarations, "}"]);
        }
        if !wrapped {
            out.push_str(&self.tail);
        }
    }
}

/// A rule a node resolves to.
pub(super) struct Rule {
    pub(super) shape: RuleShape,
    pub(super) class: String,
    pub(super) declarations: String,
}

/// Every rule of a node, by layer and with the ones that always apply first in each.
pub(super) fn rules_of(resolved: ResolvedNodeStyle) -> Vec<Rule> {
    let mut rules: Vec<Rule> = Vec::new();
    let mut push = |layer, class: String, css: Option<&str>, declarations: String| {
        if rules.iter().any(|rule| rule.class == class) {
            return;
        }
        let parsed = match css {
            Some(css) => RuleShape::parse(layer, &class, css),
            None => Some((RuleShape::bare(layer), declarations)),
        };
        if let Some((shape, declarations)) = parsed
            && !declarations.is_empty()
        {
            rules.push(Rule { shape, class, declarations });
        }
    };
    for (class, declarations) in resolved.base_class_rules {
        push(None, class.into_owned(), None, declarations.into_owned());
    }
    let cursor = resolved.cursor_rule.map(|(class, d)| (class.to_owned(), d.to_owned()));
    for (class, declarations) in resolved.structural_rule.into_iter().chain(cursor).chain(resolved.class_rules) {
        if is_wrapped_rule(&declarations) {
            push(Some(0), class, Some(&declarations), String::new());
        } else {
            push(Some(0), class, None, declarations);
        }
    }
    for rule in resolved.media_rules {
        let layer = match rule.tier {
            ConditionalTier::Media => 1,
            ConditionalTier::Container => 2,
        };
        let css = rule.to_css_rule();
        push(Some(layer), rule.class_name, Some(&css), String::new());
    }
    for rule in resolved.style_rules {
        push(Some(rule.layer_rank), rule.class_name, Some(&rule.css_rule), String::new());
    }
    rules.sort_by_key(|rule| (rule.shape.layer, !rule.shape.is_bare()));
    rules
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rewritten(class: &str, css: &str) -> String {
        let (shape, declarations) = RuleShape::parse(Some(1), class, css).expect("a rule");
        let mut out = String::new();
        let (before, tail) = shape.wrapper().unwrap_or_default();
        out.push_str(before);
        shape.write("html", &[".x", "[y]"], &declarations.to_uppercase(), &mut out);
        out + tail
    }

    #[test]
    fn a_rule_is_written_again_for_other_elements() {
        for (css, expected) in [
            (".a{top:0}", "html .x,html [y]{TOP:0}"),
            ("@media (hover:hover){.a.a:where(:hover){top:0}}", "@media (hover:hover){html .x:where(:hover),html [y]:where(:hover){TOP:0}}"),
            (":where(.g:hover) .a{top:0}", ":where(.g:hover) :is(html .x),:where(.g:hover) :is(html [y]){TOP:0}"),
            (".a:where([data-k=\"{}\"]){content:\"}\"}", "html .x:where([data-k=\"{}\"]),html [y]:where([data-k=\"{}\"]){CONTENT:\"}\"}"),
            (
                "@container c{.a{top:0}}@supports not (x:y){@scope (.s){:scope .a{top:0}}}",
                "@container c{html .x,html [y]{TOP:0}}@supports not (x:y){@scope (.s){:scope :is(html .x),:scope :is(html [y]){TOP:0}}}",
            ),
        ] {
            assert_eq!(rewritten("a", css), expected);
        }
    }

    #[test]
    fn the_weight_is_how_often_the_class_stands_there() {
        for (css, weight) in [(".ab{top:0}", 1), ("@media print{.ab.ab.ab:where(:hover){top:0}}", 3)] {
            assert_eq!(RuleShape::parse(None, "ab", css).expect("a rule").0.weight, weight);
        }
        assert!(RuleShape::parse(None, "b", ".ab{top:0}").is_none());
    }
}
