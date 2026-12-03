//! `Scroll`, `Image`, `TextInput`, and `Link` sparse tables.

use nve_store::{word_flags, NveTable, Res, Rgba, Str, WordEnum};

use crate::input_hints::{AutofillHint, InputMode};

use super::resources::ImageSrc;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ScrollAxes {
    #[default]
    Vertical = 0,
    Horizontal = 1,
    Both = 2,
    None = 3,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Scrollbars {
    #[default]
    Auto = 0,
    Always = 1,
    Never = 2,
}

/// CSS `overscroll-behavior` per-axis chaining and boundary bounce control.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum OverscrollBehavior {
    #[default]
    Auto = 0,
    Contain = 1,
    None = 2,
}

impl OverscrollBehavior {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("auto") {
            Some(Self::Auto)
        } else if s.eq_ignore_ascii_case("contain") {
            Some(Self::Contain)
        } else if s.eq_ignore_ascii_case("none") {
            Some(Self::None)
        } else {
            None
        }
    }
}

/// CSS `overflow-anchor` scroll-anchoring opt-out.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum OverflowAnchor {
    #[default]
    Auto = 0,
    None = 1,
}

impl OverflowAnchor {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("auto") {
            Some(Self::Auto)
        } else if s.eq_ignore_ascii_case("none") {
            Some(Self::None)
        } else {
            None
        }
    }
}

/// Scroll container configuration and virtualization hints.
/// Presence replaces `ComponentKind::ScrollView`.
#[derive(NveTable)]
#[nve_table(
    name = "nve.scroll",
    storage = "sparse",
    flags = "publish",
    events = nve_abi::ScrollEvent
)]
pub struct Scroll {
    #[effect(realize, layout, composite)]
    pub axes: ScrollAxes,
    #[effect(paint)]
    pub scrollbars: Scrollbars,
    #[effect(paint)]
    pub overscroll_behavior_x: OverscrollBehavior,
    #[effect(paint)]
    pub overscroll_behavior_y: OverscrollBehavior,
    #[effect(paint)]
    pub overflow_anchor: OverflowAnchor,
    #[effect(composite)]
    pub paging: bool,
    #[effect(composite)]
    pub bounce: bool,
    /// Optional virtualized top spacer offset in px (`None` = none).
    #[effect(layout, composite)]
    pub virtual_top_spacer: Option<f32>,
    /// Optional virtualized total content width in px (`None` = derived).
    #[effect(layout, composite)]
    pub virtual_total_width: Option<f32>,
    /// Optional virtualized total content height in px (`None` = derived).
    #[effect(layout, composite)]
    pub virtual_total_height: Option<f32>,
    /// Optional programmatic scroll-Y target (`None` = unchanged).
    #[effect(composite)]
    pub requested_scroll_y: Option<f32>,
    /// Optional programmatic scroll-X target (`None` = unchanged).
    #[effect(composite)]
    pub requested_scroll_x: Option<f32>,
    /// Monotonic sequence number for programmatic scroll sync (`0` = no request; incrementing
    /// applies `(requested_scroll_x, requested_scroll_y)` exactly once, including repeat jumps).
    #[effect(composite)]
    pub requested_scroll_seq: u32,
}

const _: () = assert!(Scroll::DESC.defaults.len() == 11);

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ImageFit {
    #[default]
    Cover = 0,
    Contain = 1,
    Fill = 2,
    None = 3,
    ScaleDown = 4,
}

impl ImageFit {

    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("cover") {
            Some(Self::Cover)
        } else if s.eq_ignore_ascii_case("contain") {
            Some(Self::Contain)
        } else if s.eq_ignore_ascii_case("fill") || s.eq_ignore_ascii_case("stretch") {
            Some(Self::Fill)
        } else if s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("center") {
            Some(Self::None)
        } else if s.eq_ignore_ascii_case("scale-down") || s.eq_ignore_ascii_case("scaledown") {
            Some(Self::ScaleDown)
        } else {
            None
        }
    }
}

/// Image and external-texture resampling filter policy.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageSampling {
    #[default]
    Auto = 0,
    Nearest = 1,
    Linear = 2,
    High = 3,
}

impl ImageSampling {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("auto") {
            Some(Self::Auto)
        } else if s.eq_ignore_ascii_case("nearest")
            || s.eq_ignore_ascii_case("pixelated")
            || s.eq_ignore_ascii_case("crisp-edges")
        {
            Some(Self::Nearest)
        } else if s.eq_ignore_ascii_case("linear") || s.eq_ignore_ascii_case("smooth") {
            Some(Self::Linear)
        } else if s.eq_ignore_ascii_case("high") || s.eq_ignore_ascii_case("high-quality") {
            Some(Self::High)
        } else {
            None
        }
    }
}

/// Image node table. Presence replaces `ComponentKind::Image`.
#[derive(NveTable)]
#[nve_table(name = "nve.image", storage = "sparse", flags = "publish | no_inline_context", priority = 50)]
pub struct Image {
    #[effect(realize, paint, measure)]
    pub src: Res<ImageSrc>,
    #[effect(semantics)]
    pub alt: Str,
    #[effect(paint)]
    pub fit: ImageFit,
    #[effect(paint)]
    #[default(ImageSampling::Auto)]
    pub sampling: ImageSampling,
    /// Optional tint color (`None` = no tint).
    #[effect(paint)]
    pub tint: Option<Rgba>,
    /// Optional intrinsic width hint in px (`None` = unknown).
    #[effect(measure)]
    pub intrinsic_width: Option<u16>,
    /// Optional intrinsic height hint in px (`None` = unknown).
    #[effect(measure)]
    pub intrinsic_height: Option<u16>,
}

const _: () = assert!(Image::DESC.words() == 7);

#[cfg(test)]
mod image_sampling_tests {
    use super::*;
    use nve_store::{ChangeSet, NodeId, NodeStore, NveTable};

    #[test]
    fn image_sampling_zero_extra_words_and_roundtrip() {
        assert_eq!(Image::DESC.words(), 7, "Image must stay 7 words (28 bytes)");
        assert_eq!(ImageSampling::parse("auto"), Some(ImageSampling::Auto));
        assert_eq!(ImageSampling::parse("NEAREST"), Some(ImageSampling::Nearest));
        assert_eq!(ImageSampling::parse("pixelated"), Some(ImageSampling::Nearest));
        assert_eq!(ImageSampling::parse("crisp-edges"), Some(ImageSampling::Nearest));
        assert_eq!(ImageSampling::parse("linear"), Some(ImageSampling::Linear));
        assert_eq!(ImageSampling::parse("smooth"), Some(ImageSampling::Linear));
        assert_eq!(ImageSampling::parse("high"), Some(ImageSampling::High));
        assert_eq!(ImageSampling::parse("high-quality"), Some(ImageSampling::High));
        assert_eq!(ImageSampling::parse("invalid"), None);

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let n = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Image>(n).fit(ImageFit::Contain);
            tx.commit_into(&mut changes);
            n
        };
        assert_eq!(store.try_row::<Image>(n).unwrap().sampling(), ImageSampling::Auto);

        for mode in [
            ImageSampling::Nearest,
            ImageSampling::Linear,
            ImageSampling::High,
            ImageSampling::Auto,
        ] {
            let mut tx = store.tx();
            tx.edit::<Image>(n).sampling(mode);
            tx.commit_into(&mut changes);
            let row = store.try_row::<Image>(n).unwrap();
            assert_eq!(row.sampling(), mode);
            assert_eq!(row.fit(), ImageFit::Contain);
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum InputKind {
    #[default]
    Text = 0,
    Email = 1,
    Password = 2,
    Tel = 3,
    Url = 4,
    Number = 5,
    Search = 6,
    Date = 7,
    Time = 8,
    Hidden = 9,
}

impl InputKind {

    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("text") {
            Some(Self::Text)
        } else if s.eq_ignore_ascii_case("email") {
            Some(Self::Email)
        } else if s.eq_ignore_ascii_case("password") {
            Some(Self::Password)
        } else if s.eq_ignore_ascii_case("tel") {
            Some(Self::Tel)
        } else if s.eq_ignore_ascii_case("url") {
            Some(Self::Url)
        } else if s.eq_ignore_ascii_case("number") {
            Some(Self::Number)
        } else if s.eq_ignore_ascii_case("search") {
            Some(Self::Search)
        } else if s.eq_ignore_ascii_case("date") {
            Some(Self::Date)
        } else if s.eq_ignore_ascii_case("time") {
            Some(Self::Time)
        } else if s.eq_ignore_ascii_case("hidden") {
            Some(Self::Hidden)
        } else {
            None
        }
    }
}

/// Text input field. Presence replaces `ComponentKind::TextInput`.
#[derive(NveTable)]
#[nve_table(
    name = "nve.text_input",
    storage = "sparse",
    flags = "publish | no_inline_context",
    priority = 40,
    events = nve_abi::TextInputEvent
)]
pub struct TextInput {
    #[effect(paint, semantics)]
    pub value: Str,
    #[effect(paint, semantics)]
    pub placeholder: Str,
    #[effect(semantics)]
    pub pattern: Str,
    #[effect(realize, measure, semantics)]
    pub multiline: bool,
    #[effect(realize, paint, semantics)]
    pub secure: bool,
    #[effect(semantics)]
    pub read_only: bool,
    #[effect(semantics)]
    pub required: bool,
    #[effect(layout, paint, semantics)]
    pub input_kind: InputKind,
    #[effect(semantics)]
    pub input_mode: InputMode,
    #[effect(semantics)]
    pub autofill: Option<AutofillHint>,
    /// Optional minimum character length (`None` = unconstrained).
    #[effect(semantics)]
    pub min_length: Option<u16>,
    /// Optional maximum character length (`None` = unconstrained).
    #[effect(semantics)]
    pub max_length: Option<u16>,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum LinkTarget {
    #[default]
    Default = 0,
    Blank = 1,
    Self_ = 2,
    Parent = 3,
}

word_flags! {
    /// Hyperlink `rel` relationship flags packed into 3 bits.
    pub struct LinkRel(u8) {
        const NOOPENER = 1 << 0;
        const NOREFERRER = 1 << 1;
        const NOFOLLOW = 1 << 2;
    }
}

/// Cross-platform hyperlink target (`<a>` on web, URL opener / link semantics on native).
#[derive(NveTable)]
#[nve_table(name = "nve.link", storage = "sparse", flags = "publish")]
pub struct Link {
    #[effect(realize, semantics)]
    pub href: Str,
    #[effect(semantics)]
    pub target: LinkTarget,
    #[effect(semantics)]
    pub rel: LinkRel,
}
