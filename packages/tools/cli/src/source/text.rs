//! Says what stands at the places an app reports.
//!
//! The app knows the file, line and column of everything on screen, but cannot read its own source:
//! it may run in a browser or on a phone. `nv dev` runs next to the source.

use std::collections::HashMap;
use std::fs;

use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_edit::{read, Asked, Document};
use nativeview_engine::devtools::{
    ComponentUse, DevToolsResponse, SourcePlace, SourceQuestion, SourceValue,
};

use super::Sources;

/// Most characters of the code at a place. It is shown in one line, and tells whether something else
/// stands there now.
const MAX_CODE_CHARS: usize = 2_000;

impl Sources {
    /// The answers to `asked`, in the same order.
    pub(super) fn read_places(&self, asked: Vec<SourceQuestion>) -> Vec<SourcePlace> {
        let mut places: Vec<_> = asked.iter().map(|question| question.place.clone()).collect();
        self.answer_questions(asked.into_iter().zip(&mut places).collect());
        places
    }

    /// Adds what stands there to every place in `response`, and where it is now. Trees list every
    /// node, so they are left out: one node at a time can be asked for.
    pub(crate) fn fill(&self, response: &mut DevToolsResponse) {
        fn of_component(c: &mut ComponentUse) -> impl Iterator<Item = &mut SourcePlace> {
            c.defined.iter_mut().chain(&mut c.used).chain(c.inputs.iter_mut().map(|(_, place)| place))
        }
        let asked = match response {
            DevToolsResponse::NodeDetail(detail) => detail.questions(),
            DevToolsResponse::HitTest(hit) => {
                let places = hit.place.iter_mut().chain(hit.components.iter_mut().flat_map(of_component));
                places.map(SourceQuestion::about).collect()
            }
            DevToolsResponse::Warnings(list) => {
                list.iter_mut().filter_map(|w| w.place.as_mut()).map(SourceQuestion::about).collect()
            }
            DevToolsResponse::Tree(_)
            | DevToolsResponse::ReactivityGraph(_)
            | DevToolsResponse::A11yAudit(_)
            | DevToolsResponse::Timeline(_)
            | DevToolsResponse::PluginList(_)
            | DevToolsResponse::PluginData { .. }
            | DevToolsResponse::PluginFrame(_)
            | DevToolsResponse::Source(_)
            | DevToolsResponse::ComponentPage(_)
            | DevToolsResponse::Component(_)
            | DevToolsResponse::Ack { .. }
            | DevToolsResponse::Error { .. } => return,
        };
        self.answer_questions(asked);
    }

    /// Reads each file once, however many places are in it.
    fn answer_questions(&self, asked: Vec<(SourceQuestion, &mut SourcePlace)>) {
        let mut files: HashMap<String, Vec<_>> = HashMap::new();
        for question in asked {
            files.entry(question.0.place.file.clone()).or_default().push(question);
        }
        let mut required: HashMap<(String, u32, u32), Vec<String>> = HashMap::new();
        for asked in files.into_values() {
            let Some(file) = self.open_file(&asked[0].0.place) else { continue };
            let document = file.document();
            // Without the places that are gone.
            let mut found = Vec::with_capacity(asked.len());
            for (question, place) in asked {
                let Some(offset) = file.find(self, &question.place) else { continue };
                let component = question.component.as_ref().map(|c| {
                    let key = (c.file.clone(), c.line, c.col);
                    required.entry(key.clone()).or_insert_with(|| self.required_inputs(c));
                    key
                });
                found.push((offset, question.input, component, place));
            }
            let nothing = Vec::new();
            let questions: Vec<_> = found
                .iter()
                .map(|(offset, input, component, _)| Asked {
                    offset: *offset,
                    input: input.as_deref(),
                    required: component.as_ref().and_then(|c| required.get(c)).unwrap_or(&nothing),
                })
                .collect();
            let codes = read(document.text(), &questions);
            for ((offset, _, _, place), code) in found.into_iter().zip(codes) {
                let Some(code) = code else { continue };
                let now = document.position(offset);
                place.now = (now != (place.line, place.col)).then_some(now);
                place.code = Some(shortened(&code.text));
                let value = code
                    .value
                    .map(|v| SourceValue { name: v.name, text: v.text, variant: v.variant });
                place.value = value.filter(|_| file.is_watched());
            }
        }
    }

    fn open_file(&self, place: &SourcePlace) -> Option<File<'_>> {
        let path = self.roots.find(&place.file)?;
        if let Some(document) = self.project.document(&canonicalize_preserving_missing(&path)) {
            return Some(File::Watched(document));
        }
        let mut document = Document::new(fs::read_to_string(path).ok()?);
        document.built(0);
        Some(File::Other(document))
    }
}

/// A file that places are in.
enum File<'a> {
    Watched(&'a Document),
    /// Of a library. It is the one the app was built from.
    Other(Document),
}

impl File<'_> {
    fn document(&self) -> &Document {
        match self {
            Self::Watched(document) => document,
            Self::Other(document) => document,
        }
    }

    fn is_watched(&self) -> bool {
        matches!(self, Self::Watched(_))
    }

    fn find(&self, sources: &Sources, place: &SourcePlace) -> Option<usize> {
        match self {
            Self::Watched(_) => sources.find(place).ok().map(|found| found.offset),
            Self::Other(document) => document.find(0, place.line, place.col),
        }
    }
}

/// The code at `offset`, as [`SourcePlace::code`] has it.
pub(super) fn code_at(document: &Document, offset: usize) -> Option<String> {
    let code = read(document.text(), &[Asked { offset, input: None, required: &[] }]).pop()??;
    Some(shortened(&code.text))
}

fn shortened(code: &str) -> String {
    code.chars().take(MAX_CODE_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use nativeview_cargo::SourceRoots;

    use super::*;

    fn code_in(sources: &Sources, file: &str, line: u32, col: u32) -> Option<String> {
        let mut place = SourcePlace { file: file.into(), line, col, ..SourcePlace::default() };
        let question = SourceQuestion::about(&mut place).0;
        let read = sources.read_places(vec![question]).remove(0);
        assert_eq!(read.value, None, "nobody can type over the source of a library");
        read.code
    }

    /// The code at a place of a file that is not watched.
    fn code(source: &str, line: u32, col: u32) -> Option<String> {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("lib.rs"), source).unwrap();
        let roots = SourceRoots::of_app(&[tmp.path().to_path_buf()]);
        code_in(&Sources { roots, ..Sources::default() }, "lib.rs", line, col)
    }

    #[test]
    fn code_is_the_expression_at_the_place() {
        let source = "fn card() {\n    Node(class: \"p-4\") {  }\n}\n";
        assert_eq!(code(source, 2, 5).as_deref(), Some("Node(class: \"p-4\")"));
        assert_eq!(code(source, 2, 17).as_deref(), Some("\"p-4\""));
    }

    #[test]
    fn columns_match_rustc_display_width() {
        // `😀` has display width 2 in rustc `Location::column()`, so `gap` starts at column 19.
        assert_eq!(code("Text(\"Größe 😀\"), gap\n", 1, 19).as_deref(), Some("gap"));
    }

    #[test]
    fn places_outside_the_file_have_no_code() {
        for (line, col) in [(0, 1), (1, 0), (9, 1), (1, 99), (2, 1)] {
            assert_eq!(code("let a = 1;\n   \n", line, col), None, "{line}:{col}");
        }
    }

    #[test]
    fn long_code_is_cut_between_characters() {
        let line = format!("\"{}\"", "ä".repeat(MAX_CODE_CHARS));
        assert_eq!(code(&line, 1, 1).unwrap().chars().count(), MAX_CODE_CHARS);
    }

    #[test]
    fn a_missing_file_has_no_code() {
        let sources = Sources::default();
        assert_eq!(code_in(&sources, "no/such.rs", 1, 1), None);
        assert_eq!(code_in(&sources, "/no/such.rs", 1, 1), None);
    }
}
