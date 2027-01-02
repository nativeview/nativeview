//! What the base stylesheet may do to every node.

/// A browser shares the style of equal elements. `inherit` for a property that does not inherit by
/// itself ends that, and in a rule for every node it makes scrolling several times as expensive.
#[test]
fn no_base_rule_for_every_node_inherits_what_css_does_not() {
    const INHERITED: [&str; 12] = [
        "color", "cursor", "direction", "font-family", "font-size", "font-style", "font-weight", "letter-spacing",
        "line-height", "text-align", "visibility", "white-space",
    ];
    let mut rules = 0;
    for rule in crate::NV_BASE_RESET_CSS.split('}') {
        let Some((selector, body)) = rule.rsplit_once('{') else { continue };
        let selector = selector.trim_start_matches(":where(");
        if !(selector.starts_with(".nv)") || selector.starts_with(".nv:not(") || selector.starts_with('*')) {
            continue;
        }
        rules += 1;
        for declaration in body.split(';') {
            let Some((property, "inherit")) = declaration.split_once(':') else { continue };
            assert!(INHERITED.contains(&property), "{selector}{{{declaration}}}");
        }
    }
    assert!(rules >= 3, "the rules for every node, found {rules}");
}
