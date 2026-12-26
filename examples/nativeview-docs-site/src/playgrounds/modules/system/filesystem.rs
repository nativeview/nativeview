//! `module-filesystem`: a note that is opened from and saved to a file of the device.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, NvModStatus};
use nativeview_app::use_direct_host;
use nativeview_filesystem::{DirectFilesystemClient, FileFilter, FilePickerOptions, SaveFileOptions, uri_file_name};
use nativeview_reactive::{LocalSignal, SharedSignal, create_effect, untrack, use_shared_signal};
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, ButtonVariant, Input, use_theme};
use nativeview_view::{View, component, view};

const NOTE: &str = "Ferry at 9:40, pier 2\nBring the blue folder\nCall Mina about the keys";

/// What the system answered.
#[derive(Clone, PartialEq)]
enum Answer {
    Open(String),
    Read(Result<Vec<u8>, NvModStatus>),
    SaveTo(String),
    Saved(Result<(), NvModStatus>),
}

fn text_files() -> Vec<FileFilter> {
    vec![FileFilter::new("Text", ["txt", "md"])]
}

#[component]
pub fn NoteEditor() -> impl View {
    let host = use_direct_host();
    let text = LocalSignal::new(NOTE.to_owned());
    let file = LocalSignal::new("Note.txt".to_owned());
    let status = LocalSignal::new("");

    let answer = SharedSignal::new(None::<Answer>);
    let answered = use_shared_signal(&answer);

    let open = {
        let (host, answer) = (host.clone(), answer.clone());
        move |()| {
            let Some(files) = host.client::<DirectFilesystemClient>() else { return };
            let answer = answer.clone();
            let options = FilePickerOptions { filters: text_files(), ..FilePickerOptions::default() };
            files.pick_files(options, Box::new(move |picked| {
                // Closing the dialog picks nothing.
                if let Some(uri) = picked.ok().and_then(|uris| uris.into_iter().next()) {
                    answer.set(Some(Answer::Open(uri)));
                }
            }));
        }
    };
    let save = {
        let (host, answer) = (host.clone(), answer.clone());
        move |()| {
            let Some(files) = host.client::<DirectFilesystemClient>() else { return };
            let answer = answer.clone();
            let options = SaveFileOptions {
                default_name: Some(file.peek()),
                filters: text_files(),
                ..SaveFileOptions::default()
            };
            files.save_file(options, Box::new(move |chosen| {
                if let Ok(Some(uri)) = chosen {
                    answer.set(Some(Answer::SaveTo(uri)));
                }
            }));
        }
    };

    create_effect(move || {
        let Some(answered) = answered.get() else { return };
        let Some(files) = host.client::<DirectFilesystemClient>() else { return };
        let answer = answer.clone();
        untrack(|| match answered {
            Answer::Open(uri) => {
                file.set(uri_file_name(&uri).unwrap_or_default());
                files.read_file(&uri, Box::new(move |bytes| _ = answer.set(Some(Answer::Read(bytes)))));
            }
            Answer::Read(bytes) => match bytes.ok().and_then(|bytes| String::from_utf8(bytes).ok()) {
                Some(opened) => {
                    text.set(opened);
                    status.set("Opened");
                }
                None => status.set("This file is not text"),
            },
            Answer::SaveTo(uri) => {
                file.set(uri_file_name(&uri).unwrap_or_default());
                let done = move |result| _ = answer.set(Some(Answer::Saved(result)));
                files.write_file(&uri, text.peek().as_bytes(), Box::new(done));
            }
            Answer::Saved(Ok(())) => status.set("Saved"),
            Answer::Saved(Err(_)) => status.set("Could not save"),
        });
    });

    view! {
        Node(style: TypedStyle::col().width_px(320.0).max_width_pct(100.0).gap(12.0)) {
            Input(
                test_id: "note-text",
                label: move || file.get(),
                multiline: true,
                value: move || text.get(),
                on_change: move |edited: String| {
                    text.set(edited);
                    status.set("Edited");
                },
            )
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(8.0)) {
                Button(label: "Open", test_id: "note-open", variant: ButtonVariant::Secondary, on_press: open)
                Button(label: "Save", test_id: "note-save", on_press: save)
                Text(
                    move || status.get(),
                    test_id: "note-status",
                    style: move || TypedStyle::new().font_size(14.0).color(use_theme().text.secondary),
                )
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("filesystem.rs"), "demo")
}

#[component]
pub fn ModuleFilesystemDemo() -> impl View {
    DemoPanel::new("pg-mod-filesystem-root").demo(NoteEditor::new()).build()
}
