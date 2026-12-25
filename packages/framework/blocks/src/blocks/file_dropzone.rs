//! Starter block: Accessible file upload dropzone (`file-dropzone`).
//! Composes `nativeview_primitives::dropzone` with `nativeview_ui::{Card, Badge, Button}`.

use nativeview_primitives::dropzone::{
    self, use_dropzone, DropzoneConfig, DropzoneFile, DropzoneRejectReason,
};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_ui::{Badge, Button, ButtonVariant, Card, CardContent};
use nativeview_view::{component, AnyView, For, Node, Prop, Text, View};

/// Accessible file staging dropzone with drag-active prompt, rejection counter, and upload/clear
/// controls.
#[component]
pub fn FileDropzone(
    #[prop(default = "Drop files here or browse".to_owned())] prompt: String,
    #[prop(default)] config: Prop<DropzoneConfig>,
    #[prop(optional, strip_option, into)] on_files: Option<Callback<Vec<DropzoneFile>>>,
    #[prop(optional, strip_option, into)]
    on_reject: Option<Callback<Vec<(DropzoneFile, DropzoneRejectReason)>>>,
) -> impl View {
    let staged = LocalSignal::new(Vec::<DropzoneFile>::new());
    let rejected_count = LocalSignal::new(0usize);

    let file_list = Node::new()
        .data_slot("file-dropzone-list")
        .class(tw!("flex-col gap-1 w-full"))
        .child(For::new(
            move || staged.get(),
            |f| format!("{}:{}", f.name, f.size_bytes),
            move |file_sig| {
                Node::new()
                    .class(tw!("flex-row items-center justify-between gap-2 rounded-md border border-border bg-background px-3 py-1.5"))
                    .child(
                        Text(move || file_sig.get().name)
                            .class(tw!("text-xs font-medium text-foreground")),
                    )
                    .child(
                        Text(move || format!("{} B", file_sig.get().size_bytes))
                            .class(tw!("text-xs text-muted-foreground")),
                    )
            },
        ));

    let prompt_text = prompt;
    Card::builder()
        .class(tw!("w-full max-w-lg"))
        .children(AnyView::new(
            CardContent::builder()
                .children(AnyView::new(
                    dropzone::Root::builder()
                        .config(config)
                        .class(tw!("flex-col items-center justify-center gap-3 rounded-lg border border-border bg-surface p-6"))
                        .on_drop(Callback::new(move |accepted: Vec<DropzoneFile>| {
                            let mut next = staged.get();
                            next.extend(accepted);
                            staged.set(next);
                        }))
                        .on_reject(Callback::new(
                            move |bad: Vec<(DropzoneFile, DropzoneRejectReason)>| {
                                rejected_count.set(rejected_count.get() + bad.len());
                                if let Some(cb) = on_reject {
                                    let _ = cb.try_call(bad);
                                }
                            },
                        ))
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-col items-center gap-2 w-full"))
                                .child(
                                    Text(move || {
                                        if use_dropzone().is_some_and(|dz| dz.is_drag_active()) {
                                            "Release to stage files".to_owned()
                                        } else {
                                            prompt_text.clone()
                                        }
                                    })
                                    .class(tw!("text-sm font-medium text-foreground")),
                                )
                                .child(
                                    Badge::builder()
                                        .label(move || {
                                            let ok = staged.get().len();
                                            let bad = rejected_count.get();
                                            if bad == 0 {
                                                format!("{ok} file(s) staged")
                                            } else {
                                                format!("{ok} staged · {bad} rejected")
                                            }
                                        })
                                        .build(),
                                )
                                .child(file_list)
                                .child(
                                    Node::new()
                                        .class(tw!("flex-row gap-2"))
                                        .child(
                                            Button::builder()
                                                .on_press(Callback::new(move |()| {
                                                    let files = staged.get();
                                                    if !files.is_empty()
                                                        && let Some(cb) = on_files
                                                    {
                                                        let _ = cb.try_call(files);
                                                    }
                                                }))
                                                .children(AnyView::new(Text("Upload")))
                                                .build(),
                                        )
                                        .child(
                                            Button::builder()
                                                .variant(ButtonVariant::Outline)
                                                .on_press(Callback::new(move |()| {
                                                    staged.set(Vec::new());
                                                    rejected_count.set(0);
                                                }))
                                                .children(AnyView::new(Text("Clear")))
                                                .build(),
                                        ),
                                ),
                        ))
                        .build(),
                ))
                .build(),
        ))
        .build()
}
