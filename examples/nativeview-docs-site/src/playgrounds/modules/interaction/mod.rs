//! Playgrounds of the modules a reader touches, types, or waits for (`clipboard`, `date-text`,
//! `gestures`, `shortcuts`), in the `pg_interaction` chunk.

mod clipboard;
mod date_text;
mod gestures;
mod shortcuts;

use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::{AnyView, define_split_view};

const CLIPBOARD: u8 = 0;
const DATE_TEXT: u8 = 1;
const GESTURES: u8 = 2;
const SHORTCUTS: u8 = 3;

define_split_view!(
    pg_interaction_split,
    "pg_interaction",
    |kind: u8| match kind {
        CLIPBOARD => AnyView::new(clipboard::ModuleClipboardDemo::new()),
        DATE_TEXT => AnyView::new(date_text::ModuleDateTextDemo::new()),
        GESTURES => AnyView::new(gestures::ModuleGesturesDemo::new()),
        SHORTCUTS => AnyView::new(shortcuts::ModuleShortcutsDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_interaction", |reg| {
            reg.register(nativeview_date_text_web::DateTextWebSystem::new());
            reg.register(nativeview_gestures_web::WebGestureSystem::new());
        });
        let _ = cx;
    }
);

pub(super) fn register(reg: &mut PlaygroundRegistry) {
    reg.register_split(
        PlaygroundMeta::new("module-clipboard", "Clipboard", clipboard::source())
            .with_description("Copy the voucher code, then paste it into the checkout.")
            .with_default_height(260),
        || pg_interaction_split(CLIPBOARD),
    );
    reg.register_split(
        PlaygroundMeta::new("module-date-text", "Date Text", date_text::source())
            .with_description("Watch the auction run out, and bid to start the time since the last bid again.")
            .with_default_height(240),
        || pg_interaction_split(DATE_TEXT),
    );
    reg.register_split(
        PlaygroundMeta::new("module-gestures", "Gestures", gestures::source())
            .with_description("Swipe through the photos, double-tap one to like it, and pinch it to look closer.")
            .with_default_height(290),
        || pg_interaction_split(GESTURES),
    );
    reg.register_split(
        PlaygroundMeta::new("module-shortcuts", "Shortcuts", shortcuts::source())
            .with_description("Click a mail, then go through the inbox with the arrow keys, archive with E, and undo.")
            .with_default_height(310),
        || pg_interaction_split(SHORTCUTS),
    );
}
