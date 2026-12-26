//! Playgrounds of the modules that open a dialog or another app of the system (`filesystem`,
//! `linking`, `media-picker`, `share`), in the `pg_system` chunk.

mod filesystem;
mod linking;
mod media_picker;
mod share;

use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::{AnyView, define_split_view};

const FILESYSTEM: u8 = 0;
const LINKING: u8 = 1;
const MEDIA_PICKER: u8 = 2;
const SHARE: u8 = 3;

define_split_view!(
    pg_system_split,
    "pg_system",
    |kind: u8| match kind {
        FILESYSTEM => AnyView::new(filesystem::ModuleFilesystemDemo::new()),
        LINKING => AnyView::new(linking::ModuleLinkingDemo::new()),
        MEDIA_PICKER => AnyView::new(media_picker::ModuleMediaPickerDemo::new()),
        SHARE => AnyView::new(share::ModuleShareDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            use nativeview_clipboard_web::{web_clipboard, web_clipboard_host_ops};
            use nativeview_filesystem_web::{web_filesystem, web_filesystem_host_ops};
            use nativeview_media_picker_web::{web_media_picker, web_media_picker_host_ops};
            use nativeview_share_web::{web_share, web_share_host_ops};

            static ON: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            crate::playgrounds::provide_host_service(&ON, |state| {
                state.register_op(Box::new(web_clipboard_host_ops(web_clipboard())));
                state.register_op(Box::new(web_filesystem_host_ops(web_filesystem())));
                state.register_op(Box::new(web_media_picker_host_ops(web_media_picker())));
                state.register_op(Box::new(web_share_host_ops(web_share())));
            });
        }
        let _ = cx;
    }
);

pub(super) fn register(reg: &mut PlaygroundRegistry) {
    reg.register_split(
        PlaygroundMeta::new("module-filesystem", "Filesystem", filesystem::source())
            .with_description("Write a note and save it as a file, or open a text file from your device. The file stays on it.")
            .with_default_height(260),
        || pg_system_split(FILESYSTEM),
    );
    reg.register_split(
        PlaygroundMeta::new("module-linking", "Linking", linking::source())
            .with_description("Each row opens the app that handles it: the browser, the phone, or the mail app.")
            .with_default_height(300),
        || pg_system_split(LINKING),
    );
    reg.register_split(
        PlaygroundMeta::new("module-media-picker", "Media Picker", media_picker::source())
            .with_description("Add up to four photos of your device. They stay on it: the page only shows them.")
            .with_default_height(320),
        || pg_system_split(MEDIA_PICKER),
    );
    reg.register_split(
        PlaygroundMeta::new("module-share", "Share", share::source())
            .with_description("Share the event with the share sheet of your system. Where there is none, the button copies the link.")
            .with_default_height(240),
        || pg_system_split(SHARE),
    );
}
