//! All edits and ranges refer to the original literal spelling. Only the style compiler and
//! prefix matcher see the decoded word.
use crate::{Class, preview, server::Document};
use nativeview_style_syntax::{KNOWN_UTILITIES, KNOWN_VARIANTS, ParsedClass};
use nativeview_view_syntax::unescape_rust_string;
use serde_json::{Value, json};
use std::ops::Range;

impl Class {
    fn utility<'a>(&'a self, raw: &'a str) -> Option<(&'a ParsedClass, &'a str, Range<usize>)> {
        let p = self.parsed.as_ref().ok()?;
        let relative = p.utility_span.start.checked_sub(self.range.start)?
            ..p.utility_span.end.checked_sub(self.range.start)?;
        let value = self
            .decoded
            .as_deref()
            .unwrap_or(raw)
            .get(relative.clone())?;
        Some((p, value, self.spelling(raw, relative)?))
    }

    fn segment<'a>(&'a self, raw: &'a str, at: usize) -> Option<(&'a str, Range<usize>, bool)> {
        let typed = raw.get(..at.checked_sub(self.range.start)?)?;
        let word = self.decoded.as_deref().unwrap_or(raw);
        let cursor = if self.decoded.is_some() {
            let decoded = unescape_rust_string(&format!("\"{typed}\""), false).ok()?;
            if !word.starts_with(&decoded) {
                return None;
            }
            decoded.len()
        } else {
            typed.len()
        };
        // Colons inside arbitrary values, function arguments and quoted strings aren't separators.
        let mut start = 0;
        let mut depth = 0usize;
        let mut quote = None;
        let mut escape = false;
        let mut end = word.len();
        let mut slash = None;
        for (i, c) in word.char_indices() {
            if i == cursor && depth > 0 {
                return None;
            }
            if escape {
                escape = false;
            } else if let Some(q) = quote {
                if c == '\\' {
                    escape = true;
                } else if c == q {
                    quote = None;
                }
            } else {
                match c {
                    '\'' | '"' if depth > 0 => quote = Some(c),
                    '[' | '(' => depth += 1,
                    ']' | ')' => depth = depth.saturating_sub(1),
                    ':' if depth == 0 && i < cursor => {
                        start = i + 1;
                        slash = None;
                    }
                    ':' if depth == 0 => {
                        end = i + 1;
                        slash = None;
                        break;
                    }
                    '/' if depth == 0 && i >= cursor && slash.is_none() => {
                        slash = Some(i);
                    }
                    _ => {}
                }
            }
        }
        if depth != 0 {
            return None;
        }
        if let Some(s) = slash {
            end = s;
        }
        if start == end && at == self.range.end {
            return Some(("", at..at, false));
        }
        let range = self.spelling(raw, start..end)?;
        let variant = word.get(..end)?.ends_with(':') && cursor < end;
        if !range.contains(&at) && range.end != at {
            return None;
        }
        Some((word.get(start..cursor)?, range, variant))
    }
}

impl Document {
    pub fn class_completion(&self, at: usize) -> Option<Value> {
        let text = &self.text.source;
        self.analysis
            .literals
            .iter()
            .find(|r| r.start <= at && at <= r.end)?;
        let token = self
            .analysis
            .classes
            .iter()
            .find(|c| c.range.start <= at && at <= c.range.end);
        let (prefix, span, variant) = match token {
            None => ("", at..at, false),
            Some(c) => match c.segment(text.get(c.range.clone())?, at) {
                Some(segment) => segment,
                None => return Some(json!([])),
            },
        };
        let range = self.text.range(&span);
        if range["start"]["line"] != range["end"]["line"] {
            return Some(json!([]));
        }
        let labels = KNOWN_UTILITIES
            .iter()
            .filter(|s| !variant && s.starts_with(prefix))
            .map(|&s| s.to_owned())
            .chain(
                KNOWN_VARIANTS
                    .iter()
                    .filter(|s| s.starts_with(prefix))
                    .map(|s| format!("{s}:")),
            );
        let colors = [
            "bg-",
            "text-",
            "border-",
            "outline-",
            "ring-",
            "ring-offset-",
        ]
        .into_iter()
        .filter(|p| !variant && prefix.starts_with(p))
        .flat_map(|p| {
            nativeview_style_syntax::SemanticColor::NAMES
                .into_iter()
                .map(move |name| format!("{p}{name}"))
        })
        .filter(|s| s.starts_with(prefix) && !KNOWN_UTILITIES.contains(&s.as_str()));
        let items = labels
            .chain(colors)
            .map(|label| {
                json!({
                    "label":label,
                    "kind":12,
                    "textEdit":{"range":range,"newText":label}
                })
            })
            .collect();
        Some(Value::Array(items))
    }

    pub fn class_hover(&self, at: usize) -> Option<Value> {
        let class = self
            .analysis
            .classes
            .iter()
            .find(|c| c.range.contains(&at))?;
        let label = self.text.source.get(class.range.clone())?;
        let (p, utility, _) = class.utility(label)?;
        let body = preview::describe(utility, p);
        Some(
            json!({"contents":{"kind":"plaintext","value":format!("{label}\n{body}")},"range":self.text.range(&class.range)}),
        )
    }

    pub fn presentation(&self, range: &Value, color: nativeview_abi::ColorRgba) -> Value {
        let Some(span) = self.text.offsets(range) else {
            return json!([]);
        };
        for class in &self.analysis.classes {
            if class.range.start > span.start || class.range.end < span.end {
                continue;
            }
            let Some(raw) = self.text.source.get(class.range.clone()) else {
                continue;
            };
            let Some((p, utility, range)) = class.utility(raw) else {
                continue;
            };
            if span != range || preview::color(utility, p).is_none() {
                continue;
            }
            let Some((prefix, _)) = utility.split_once('-') else {
                continue;
            };
            let label = format!("{prefix}-[{}]", color.hex_css());
            return json!([{"label":label,"textEdit":{"range":self.text.range(&span),"newText":label}}]);
        }
        json!([])
    }

    pub fn colors(&self) -> Value {
        let unit = |v: u8| f64::from(v) / 255.0;
        let entries = self
            .analysis
            .classes
            .iter()
            .filter_map(|class| {
                let raw = self.text.source.get(class.range.clone())?;
                let (p, utility, span) = class.utility(raw)?;
                let (_, c) = preview::color(utility, p)?;
                Some(json!({
                    "range":self.text.range(&span),
                    "color":{"red":unit(c.r),"green":unit(c.g),"blue":unit(c.b),"alpha":unit(c.a)}
                }))
            })
            .collect();
        Value::Array(entries)
    }
}
