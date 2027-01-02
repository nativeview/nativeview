//! Playgrounds of the modules a reader touches, types, or waits for (`accessibility`, `clipboard`,
//! `date-text`, `gestures`, `inspector`, `island`, `layout-yoga`, `scroll-physics`, `shortcuts`,
//! `tv`), in the `pg_interaction` chunk.

mod accessibility;
mod clipboard;
mod date_text;
mod gestures;
mod inspector;
mod island;
mod layout_yoga;
mod scroll_physics;
mod shortcuts;
mod tv;

use crate::playgrounds::source::demo_source;
use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::{AnyView, define_split_view};

const CLIPBOARD: u8 = 0;
const DATE_TEXT: u8 = 1;
const GESTURES: u8 = 2;
const SHORTCUTS: u8 = 3;
const ACCESSIBILITY: u8 = 4;
const INSPECTOR: u8 = 5;
const ISLAND: u8 = 6;
const TV: u8 = 7;
const SCROLL_PHYSICS: u8 = 8;
const LAYOUT_YOGA: u8 = 9;

define_split_view!(
    pg_interaction_split,
    "pg_interaction",
    |kind: u8| match kind {
        CLIPBOARD => AnyView::new(clipboard::ModuleClipboardDemo::new()),
        DATE_TEXT => AnyView::new(date_text::ModuleDateTextDemo::new()),
        GESTURES => AnyView::new(gestures::ModuleGesturesDemo::new()),
        SHORTCUTS => AnyView::new(shortcuts::ModuleShortcutsDemo::new()),
        ACCESSIBILITY => AnyView::new(accessibility::ModuleAccessibilityDemo::new()),
        INSPECTOR => AnyView::new(inspector::ModuleInspectorDemo::new()),
        ISLAND => AnyView::new(island::ModuleIslandDemo::new()),
        TV => AnyView::new(tv::ModuleTvDemo::new()),
        SCROLL_PHYSICS => AnyView::new(scroll_physics::ModuleScrollPhysicsDemo::new()),
        LAYOUT_YOGA => AnyView::new(layout_yoga::ModuleLayoutYogaDemo::new()),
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
        PlaygroundMeta::new("module-clipboard", "Clipboard", demo_source(clipboard::FILE))
            .with_description("Copy the voucher code, then paste it into the checkout.")
            .with_default_height(260),
        || pg_interaction_split(CLIPBOARD),
    );
    reg.register_split(
        PlaygroundMeta::new("module-date-text", "Date Text", demo_source(date_text::FILE))
            .with_description("Watch the auction run out, and bid to start the time since the last bid again.")
            .with_default_height(240),
        || pg_interaction_split(DATE_TEXT),
    );
    reg.register_split(
        PlaygroundMeta::new("module-gestures", "Gestures", demo_source(gestures::FILE))
            .with_description("Swipe through the photos, double-tap one to like it, and pinch it to look closer.")
            .with_default_height(290),
        || pg_interaction_split(GESTURES),
    );
    reg.register_split(
        PlaygroundMeta::new("module-shortcuts", "Shortcuts", demo_source(shortcuts::FILE))
            .with_description("Click a mail, then go through the inbox with the arrow keys, archive with E, and undo.")
            .with_default_height(310),
        || pg_interaction_split(SHORTCUTS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-accessibility", "Accessibility", demo_source(accessibility::FILE))
            .with_description("Sort or filter the departures board: table coordinates, sort direction, and set counts update for screen readers.")
            .with_default_height(320),
        || pg_interaction_split(ACCESSIBILITY),
    );
    reg.register_split(
        PlaygroundMeta::new("module-inspector", "Inspector", demo_source(inspector::FILE))
            .with_description("Turn on the live layout inspector to measure box padding, spot paint flashes, and inspect stacking layers on this ticket.")
            .with_default_height(300),
        || pg_interaction_split(INSPECTOR),
    );
    reg.register_split(
        PlaygroundMeta::new("module-island", "Island", demo_source(island::FILE))
            .with_description("The comment card stays asleep until its trigger fires, and can pause or queue a clean reset.")
            .with_default_height(320),
        || pg_interaction_split(ISLAND),
    );
    reg.register_split(
        PlaygroundMeta::new("module-tv", "TV & D-Pad Navigation", demo_source(tv::FILE))
            .with_description("Move across the shelf with arrow keys or the D-Pad: each row remembers its last focused card inside the 5% title-safe frame.")
            .with_default_height(340),
        || pg_interaction_split(TV),
    );
    reg.register_split(
        PlaygroundMeta::new("module-scroll-physics", "Scroll Physics", demo_source(scroll_physics::FILE))
            .with_description("Drag between chapters or pull past the edge to compare Apple and Android rubber-banding against Windows and Linux hard clamping.")
            .with_default_height(280),
        || pg_interaction_split(SCROLL_PHYSICS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-layout-yoga", "Yoga Layout Engine", demo_source(layout_yoga::FILE))
            .with_description("Configure a flexbox row, toggle flex_grow and justify_content, and inspect computed layout coordinates.")
            .with_default_height(260),
        || pg_interaction_split(LAYOUT_YOGA),
    );
}
