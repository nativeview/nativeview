//! Declarative `#[nativeview_hybrid_spec]` + `#[nv_hybrid_view]` contract for `EmbedCard`.
//!
//! Single source of truth for Rust (`EmbedCardProps`, `ThemeTone`, `CardBadge`, typed event
//! encoders) AND all 6 foreign host export targets (`web-pkg`, `rn-pkg`, `nitro-ui-pkg`,
//! SwiftUI, Compose, Flutter).

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "io.github.nativeview.embed_card")]
pub mod embed_card_spec {
    /// Visual accent palette for the embedded card.
    #[nv_hybrid_enum]
    #[repr(u32)]
    pub enum ThemeTone {
        Ocean = 0,
        Sunset = 1,
        Forest = 2,
    }

    /// Highlighted status badge rendered in the card header.
    #[nv_hybrid_struct]
    pub struct CardBadge {
        pub label: String,
        pub highlighted: bool,
    }

    /// Interactive embeddable NV card demonstrating typed props, structured structs,
    /// native SVG rendering, outbound binary events, and imperative host commands.
    #[nv_hybrid_view(name = "EmbedCard")]
    pub trait EmbedCardSpec {
        /// Card heading text.
        #[prop(default = "Embedded NV Card")]
        fn title(&self) -> String;

        /// Initial / host-controlled counter value.
        #[prop(default = 0)]
        fn count(&self) -> i32;

        /// Palette tone selecting accent colors.
        #[prop(default = ThemeTone::Ocean)]
        fn tone(&self) -> ThemeTone;

        /// Selectable tag chips displayed below the counter bar.
        #[prop]
        fn tags(&self) -> Vec<String>;

        /// Optional structured header badge.
        #[prop]
        fn badge(&self) -> Option<CardBadge>;

        /// Emitted when the counter changes via user button press or imperative reset.
        #[event]
        fn on_increment(&self, new_count: i32, source: String);

        /// Emitted when the user presses one of the tag chips.
        #[event]
        fn on_tag_select(&self, index: i32, tag: String);

        /// Imperative host method resetting the counter back to `0`.
        fn reset_count(&self);
    }
}

pub use embed_card_spec::*;
