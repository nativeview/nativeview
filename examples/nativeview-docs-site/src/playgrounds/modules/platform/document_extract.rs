//! `module-document-extract`: one search over files of three formats.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_document_extract::{ExtractOptions, ExtractedDocument, extract_bytes};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{Input, use_theme};
use nativeview_view::{AnyView, Match, View, component, view};

/// Reads the text of every file it can read.
fn read_all(files: &[(&str, &[u8])]) -> Vec<ExtractedDocument> {
    let options = ExtractOptions::default();
    files.iter().filter_map(|(name, bytes)| extract_bytes(name, bytes, &options).ok()).collect()
}

/// The lines that contain `query`, each with the name of its file.
fn find(documents: &[ExtractedDocument], query: &str) -> Vec<(String, String)> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let lines = documents.iter().flat_map(|doc| doc.text.lines().map(move |line| (doc.name.clone(), line.trim().to_owned())));
    lines.filter(|(_, line)| line.to_lowercase().contains(&query)).collect()
}

#[component]
pub fn FileSearch(files: Vec<(&'static str, &'static [u8])>) -> impl View {
    let query = LocalSignal::new("rent".to_owned());
    let documents = read_all(&files);
    let names: Vec<String> = documents.iter().map(|doc| doc.name.clone()).collect();

    let results = Match::new(
        move || find(&documents, &query.get()),
        |found: &Vec<(String, String)>| {
            if found.is_empty() {
                return AnyView::new(view! {
                    Text(
                        "Nothing found.",
                        test_id: "file-search-empty",
                        style: move || TypedStyle::new().font_size(14.0).color(use_theme().text.secondary),
                    )
                });
            }
            let found: Vec<AnyView> = found
                .iter()
                .map(|(file, line)| AnyView::new(FoundLine::new(file.clone(), line.clone())))
                .collect();
            AnyView::new(found)
        },
    );

    view! {
        Node(style: TypedStyle::col().width_px(320.0).max_width_pct(100.0).gap(12.0)) {
            Input(
                test_id: "file-search",
                label: "Search your files",
                helper_text: names.join(", "),
                value: move || query.get(),
                on_change: move |text: String| query.set(text),
            )
            Node(test_id: "file-search-results", style: TypedStyle::col().min_height_px(108.0).gap(10.0)) {
                {results}
            }
        }
    }
}

#[component]
fn FoundLine(file: String, line: String) -> impl View {
    view! {
        Node(style: TypedStyle::col().gap(2.0)) {
            Text(
                line,
                style: move || TypedStyle::new().font_size(15.0).color(use_theme().text.primary),
            )
            Text(
                file,
                style: move || TypedStyle::new().font_size(13.0).color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

const FILES: [(&str, &[u8]); 3] = [
    ("Lease.pdf", include_bytes!("../../../../assets/media/lease.pdf")),
    ("Notes.docx", include_bytes!("../../../../assets/media/notes.docx")),
    ("Pancakes.html", include_bytes!("../../../../assets/media/pancakes.html")),
];

pub(super) fn source() -> &'static str {
    region(include_str!("document_extract.rs"), "demo")
}

#[component]
pub fn ModuleDocumentExtractDemo() -> impl View {
    DemoPanel::new("pg-mod-document-extract-root").demo(FileSearch::new(FILES.to_vec())).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files_with(query: &str) -> Vec<String> {
        find(&read_all(&FILES), query).into_iter().map(|(file, _)| file).collect()
    }

    #[test]
    fn every_file_is_read_and_found_by_its_text() {
        assert_eq!(read_all(&FILES).len(), 3);
        assert_eq!(files_with("rent"), ["Lease.pdf", "Lease.pdf"]);
        assert_eq!(files_with(" BUDGET "), ["Notes.docx"]);
        assert_eq!(files_with("½ l milk"), ["Pancakes.html"]);
        assert_eq!(files_with("minutes, then"), ["Pancakes.html"]);
        assert!(files_with("umbrella").is_empty() && files_with("  ").is_empty());
    }
}
