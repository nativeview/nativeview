//! Declarations of two rules against each other.

/// Calls `found` with the top-level declarations of `css`. Nested blocks (`& .child{...}`) are left
/// out as a whole, whatever `;` they have inside.
fn for_each_declaration<'a>(css: &'a str, mut found: impl FnMut(&'a str, &'a str)) {
    let mut push = |part: &'a str| {
        if let Some((property, value)) = part.split_once(':')
            && !property.trim().is_empty()
        {
            found(property.trim(), value.trim());
        }
    };
    let (mut depth, mut start) = (0usize, 0usize);
    for (at, byte) in unquoted(css) {
        match byte {
            b'{' => depth += 1,
            b'}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    start = at + 1;
                }
            }
            b';' if depth == 0 => {
                push(&css[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    if depth == 0 {
        push(&css[start..]);
    }
}

/// The bytes of `css` outside of strings, with their places.
pub(super) fn unquoted(css: &str) -> impl Iterator<Item = (usize, u8)> + '_ {
    let (mut quote, mut escaped) = (0u8, false);
    css.bytes().enumerate().filter(move |&(_, byte)| {
        if quote == 0 {
            if matches!(byte, b'"' | b'\'') {
                quote = byte;
            }
            return quote == 0;
        }
        if escaped {
            escaped = false;
        } else if byte == b'\\' {
            escaped = true;
        } else if byte == quote {
            quote = 0;
        }
        false
    })
}

/// The declarations of a rule that count: the last one of every property, in order.
#[derive(Default)]
pub(super) struct Declarations<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Declarations<'a> {
    pub(super) fn of(css: &'a str) -> Self {
        let mut all = Self::default();
        all.extend(css);
        all
    }

    /// Adds the declarations of a rule that wins over the ones so far.
    pub(super) fn extend(&mut self, css: &'a str) {
        for_each_declaration(css, |property, value| {
            // A `background` also ends the color, the image and the rest from before it.
            let ends = |earlier: &str| {
                property == "background" && earlier.starts_with("background-") && earlier != "background-blend-mode"
            };
            self.0.retain(|(earlier, _)| *earlier != property && !ends(earlier));
            self.0.push((property, value));
        });
    }

    pub(super) fn get(&self, property: &str) -> Option<&'a str> {
        self.0.iter().find(|(p, _)| *p == property).map(|(_, value)| *value)
    }

    /// Whether one of them has a say in `property`.
    pub(super) fn touch(&self, property: &str) -> bool {
        self.0.iter().any(|(own, _)| overlap(own, property))
    }

    pub(super) fn properties(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.0.iter().map(|(property, _)| *property)
    }

    /// Only what `variant` changes of `self`. What it no longer has goes back to `below`, the
    /// declarations of the same layer that always apply, or to the layer before.
    pub(super) fn changes_to(&self, variant: &Self, below: &Self) -> String {
        let mut out = String::new();
        // Written so far: what stays is written again after it where both have a say.
        let mut written: Vec<&str> = Vec::new();
        for (property, value) in &self.0 {
            if variant.get(property).is_none() {
                let important = is_important(value);
                write(&mut out, property, "revert-layer", important);
                written.push(property);
                let from = written.len();
                for (own, value) in &below.0 {
                    if overlap(own, property) || written[from..].iter().any(|w| overlap(w, own)) {
                        write(&mut out, own, value, important);
                        written.push(own);
                    }
                }
            }
        }
        for (property, value) in &variant.0 {
            let before = self.get(property);
            if before != Some(value) || written.iter().any(|w| w != property && overlap(w, property)) {
                write(&mut out, property, value, before.is_some_and(is_important));
                written.push(property);
            }
        }
        out
    }

    /// Takes every declaration back, as if the rule was not there.
    pub(super) fn taken_back(&self, below: &Self) -> String {
        self.changes_to(&Self::default(), below)
    }

    /// The `style` attribute of `self` hides what the classes of a node say. These are the
    /// declarations about what `variant`, the attribute of the other appearance, no longer has.
    pub(super) fn uncovered_by(&self, variant: &Self, class: &Self) -> String {
        let mut out = String::new();
        let gone = Self(self.0.iter().filter(|(p, _)| variant.get(p).is_none()).copied().collect());
        for (property, value) in class.0.iter().filter(|(p, _)| gone.touch(p)) {
            write(&mut out, property, value, true);
        }
        out
    }

    /// Only what `variant` changes of `self`, both the value of a `style` attribute.
    pub(super) fn inline_changes_to(&self, variant: &Self) -> String {
        let mut out = String::new();
        for (property, _) in self.0.iter().filter(|(p, _)| variant.get(p).is_none()) {
            write(&mut out, property, "unset", true);
        }
        for (property, value) in variant.0.iter().filter(|(p, v)| self.get(p) != Some(v)) {
            write(&mut out, property, value, true);
        }
        out
    }
}

fn is_important(value: &str) -> bool {
    value.ends_with("!important")
}

fn write(out: &mut String, property: &str, value: &str, important: bool) {
    let important = if important && !is_important(value) { "!important" } else { "" };
    out.extend([property, ":", value, important, ";"]);
}

/// Whether there is something that both set. Apart from a shorthand with its parts, these are a side
/// and a part of all sides of a border.
fn overlap(one: &str, other: &str) -> bool {
    let side = |property: &str| matches!(property, "border-top" | "border-right" | "border-bottom" | "border-left");
    let part = |property: &str| matches!(property, "border-width" | "border-style" | "border-color");
    covers(one, other) || covers(other, one) || side(one) && part(other) || part(one) && side(other)
}

/// Whether `shorthand` sets `property` too: `border-color` is in `border-top-color`, `background` in
/// `background-clip`. `border` leaves the radius alone.
fn covers(shorthand: &str, property: &str) -> bool {
    if property.ends_with("-radius") && !shorthand.ends_with("-radius") {
        return false;
    }
    let mut parts = property.split('-');
    let mut wanted = shorthand.split('-');
    wanted.next() == parts.next() && wanted.all(|part| parts.any(|p| p == part))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(base: &str, variant: &str, below: &str) -> String {
        Declarations::of(base).changes_to(&Declarations::of(variant), &Declarations::of(below))
    }

    #[test]
    fn a_change_has_the_last_value_of_a_property_and_no_nested_block() {
        let base = "color:red;color:blue;& .a{color:red;top:0}gap:1px";
        assert_eq!(changes(base, "color:blue;gap:1px;", ""), "");
        assert_eq!(changes(base, "color:blue;color:red;gap:1px;& .a{color:blue}", ""), "color:red;");
        assert_eq!(changes("content:\"a;b:\\\"}\";", "content:\"c\";top:0", ""), "content:\"c\";top:0;");
    }

    #[test]
    fn a_property_the_variant_has_not_goes_back_to_what_is_below() {
        assert_eq!(changes("color:red;top:0;", "top:0;", ""), "color:revert-layer;");
        assert_eq!(changes("color:red;", "", "gap:1px;color:blue;"), "color:revert-layer;color:blue;");
        assert_eq!(
            changes("border-bottom-style:solid;", "", "border:1px;color:red;border-top-width:3px;"),
            "border-bottom-style:revert-layer;border:1px;border-top-width:3px;",
            "the side that the shorthand below takes away"
        );
        let side = "border-top-color:blue;";
        assert_eq!(changes("border-color:red;", "", side), format!("border-color:revert-layer;{side}"));
    }

    #[test]
    fn a_shorthand_does_not_take_away_what_stays() {
        assert_eq!(
            changes("background:red;background-clip:text;", "background:blue;background-clip:text;", ""),
            "background:blue;background-clip:text;"
        );
        assert_eq!(
            changes("border-color:red;border-top-color:pink;color:red;", "border-color:blue;border-top-color:pink;color:red;", ""),
            "border-color:blue;border-top-color:pink;"
        );
        assert_eq!(
            changes("border:1px;border-radius:4px;border-top-left-radius:0;", "border:2px;border-radius:5px;border-top-left-radius:0;", ""),
            "border:2px;border-radius:5px;border-top-left-radius:0;"
        );
        assert_eq!(changes("border:1px;border-radius:4px;", "border:2px;border-radius:4px;", ""), "border:2px;");
        assert_eq!(
            changes("background:red;", "background-clip:text;", ""),
            "background:revert-layer;background-clip:text;"
        );
    }

    #[test]
    fn a_color_under_a_later_background_does_not_count() {
        let fill = |color: &str| format!("background-color:{color};background:linear-gradient(red,blue);");
        assert_eq!(changes(&fill("red"), &fill("blue"), ""), "");
        let after = |color: &str| format!("background:linear-gradient(red,blue);background-color:{color};");
        assert_eq!(changes(&after("red"), &after("blue"), ""), "background-color:blue;");
    }

    #[test]
    fn what_goes_back_leaves_the_shorthand_that_stays() {
        assert_eq!(
            changes("border:2px solid red;border-top-color:blue;", "border:2px solid red;", ""),
            "border-top-color:revert-layer;border:2px solid red;"
        );
        assert_eq!(
            changes("border-color:red;border-right:3px solid;", "border-color:red;border-top:3px solid;", ""),
            "border-right:revert-layer;border-color:red;border-top:3px solid;"
        );
        assert_eq!(
            changes("border:1px;border-top-color:blue;", "border:1px;border-left-color:red;", ""),
            "border-top-color:revert-layer;border:1px;border-left-color:red;"
        );
    }

    #[test]
    fn a_change_of_an_important_declaration_is_important() {
        assert_eq!(changes("display:none!important;", "display:flex;", ""), "display:flex!important;");
        assert_eq!(changes("display:none!important;", "", ""), "display:revert-layer!important;");
        assert_eq!(changes("", "display:none!important;", ""), "display:none!important;");
    }

    #[test]
    fn a_change_of_the_style_attribute_beats_the_attribute() {
        let (base, variant) = (Declarations::of("--a:1;--b:1;--c:1"), Declarations::of("--a:2;--b:1;--d:1"));
        assert_eq!(base.inline_changes_to(&variant), "--c:unset!important;--a:2!important;--d:1!important;");
    }
}
