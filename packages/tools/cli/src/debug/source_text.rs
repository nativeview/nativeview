//! Adds the source text to the places an app reports.
//!
//! The app knows the file, line and column of everything on screen, but cannot read its own source:
//! it may run in a browser or on a phone. `nv dev` runs next to the source.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use nativeview_cargo::SourceRoots;
use nativeview_engine::devtools::{ComponentUse, DevToolsResponse, SourcePlace};

/// Most characters shown of a line.
const MAX_CODE_CHARS: usize = 120;

/// Reads the source of the watched app.
#[derive(Debug, Default)]
pub(crate) struct SourceText {
    roots: SourceRoots,
}

impl SourceText {
    pub(crate) fn new(watched: &[PathBuf]) -> Self {
        Self { roots: SourceRoots::of_app(watched) }
    }

    /// Adds the text to every place in `response`, except in trees: they list every node, and one
    /// node at a time can be asked for.
    pub(crate) fn fill(&self, response: &mut DevToolsResponse) {
        let mut files = Files { roots: &self.roots, lines: HashMap::new() };
        match response {
            DevToolsResponse::NodeDetail(detail) => {
                files.fill(&mut detail.place);
                files.fill_components(&mut detail.components);
                let fields = detail.tables.iter_mut().flat_map(|t| &mut t.fields);
                files.fill(fields.flat_map(|f| &mut f.places));
            }
            DevToolsResponse::HitTest(hit) => {
                files.fill(&mut hit.place);
                files.fill_components(&mut hit.components);
            }
            DevToolsResponse::Warnings(list) => {
                files.fill(list.iter_mut().filter_map(|w| w.place.as_mut()));
            }
            DevToolsResponse::Tree(_)
            | DevToolsResponse::ReactivityGraph(_)
            | DevToolsResponse::A11yAudit(_)
            | DevToolsResponse::Timeline(_)
            | DevToolsResponse::PluginList(_)
            | DevToolsResponse::PluginData { .. }
            | DevToolsResponse::PluginFrame(_)
            | DevToolsResponse::Ack { .. }
            | DevToolsResponse::Error { .. } => {}
        }
    }
}

/// The files one response refers to, each read once.
struct Files<'a> {
    roots: &'a SourceRoots,
    lines: HashMap<String, Option<Vec<String>>>,
}

impl Files<'_> {
    fn fill<'p>(&mut self, places: impl IntoIterator<Item = &'p mut SourcePlace>) {
        for place in places {
            place.code = self.code(place);
        }
    }

    fn fill_components(&mut self, components: &mut [ComponentUse]) {
        for c in components {
            self.fill(c.defined.iter_mut().chain(&mut c.used));
            self.fill(c.inputs.iter_mut().map(|(_, place)| place));
        }
    }

    /// The expression at `place`, or its first line.
    fn code(&mut self, place: &SourcePlace) -> Option<String> {
        let roots = self.roots;
        let lines = self
            .lines
            .entry(place.file.clone())
            .or_insert_with(|| {
                let text = fs::read_to_string(roots.find(&place.file)?).ok()?;
                Some(text.lines().map(str::to_owned).collect())
            })
            .as_ref()?;
        let line = lines.get(place.line.checked_sub(1)? as usize)?;
        // `Location::column` counts characters.
        let start = line.char_indices().nth(place.col.checked_sub(1)? as usize)?.0;
        let code: String = expression(&line[start..]).chars().take(MAX_CODE_CHARS).collect();
        (!code.is_empty()).then_some(code)
    }
}

/// The part of `line` up to the end of the expression it starts with: a string, a call, or a named
/// argument with its value. An expression that goes on in the next line ends with this one.
fn expression(line: &str) -> &str {
    let mut depth = 0u32;
    let mut quoted = false;
    let mut chars = line.char_indices();
    while let Some((at, c)) = chars.next() {
        let past = at + c.len_utf8();
        match c {
            '\\' if quoted => {
                chars.next();
            }
            '"' => {
                quoted = !quoted;
                if !quoted && depth == 0 && line.starts_with('"') {
                    return &line[..past];
                }
            }
            _ if quoted => {}
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => return line[..at].trim_end(),
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return &line[..past];
                }
            }
            ',' | ';' if depth == 0 => return line[..at].trim_end(),
            _ => {}
        }
    }
    line.trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(file: &str, line: u32, col: u32) -> SourcePlace {
        SourcePlace { file: file.into(), line, col, code: None }
    }

    fn code(source: &str, line: u32, col: u32) -> Option<String> {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("lib.rs"), source).unwrap();
        let roots = SourceRoots::of_app(&[tmp.path().to_path_buf()]);
        Files { roots: &roots, lines: HashMap::new() }.code(&place("lib.rs", line, col))
    }

    #[test]
    fn code_is_the_expression_at_the_place() {
        let source = "fn card() {\n    Node(class: \"p-4\") {  \n}\n";
        assert_eq!(code(source, 2, 5).as_deref(), Some("Node(class: \"p-4\")"));
        assert_eq!(code(source, 2, 17).as_deref(), Some("\"p-4\""));
    }

    #[test]
    fn an_expression_ends_where_it_ends() {
        for (line, expected) in [
            (r#"title: "a, b", wide: true"#, r#"title: "a, b""#),
            (r#""say \"hi\"") {"#, r#""say \"hi\"""#),
            (r#"children((a, [b, c])));"#, "children((a, [b, c]))"),
            ("padding(4.0).gap(2.0)", "padding(4.0)"),
            ("active: move || {", "active: move || {"),
            ("Card(", "Card("),
            ("Plain", "Plain"),
            ("wide)", "wide"),
            ("handle: handle,", "handle: handle"),
            ("Text(\"open", "Text(\"open"),
        ] {
            assert_eq!(expression(line), expected, "{line}");
        }
    }

    #[test]
    fn columns_count_characters() {
        assert_eq!(code("Text(\"Größe 😀\"), gap\n", 1, 18).as_deref(), Some("gap"));
    }

    #[test]
    fn places_outside_the_file_have_no_code() {
        for (line, col) in [(0, 1), (1, 0), (9, 1), (1, 99), (2, 1)] {
            assert_eq!(code("let a = 1;\n   \n", line, col), None, "{line}:{col}");
        }
    }

    #[test]
    fn long_lines_are_cut_between_characters() {
        let line = "ä".repeat(500);
        assert_eq!(code(&line, 1, 1).unwrap().chars().count(), MAX_CODE_CHARS);
    }

    #[test]
    fn a_missing_file_has_no_code() {
        let mut files = Files { roots: &SourceRoots::default(), lines: HashMap::new() };
        assert_eq!(files.code(&place("no/such.rs", 1, 1)), None);
        assert_eq!(files.code(&place("/no/such.rs", 1, 1)), None);
    }
}
