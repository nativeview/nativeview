//! Mobile Craft demo: a mobile workspace home screen uniting true transparent shape cutouts
//! (`BadgeAnchor` & `AvatarGroup`), rounded-dash circular rings (`DashPattern::rounded_even`),
//! continuous-squircle inner-glow `IconTile`s, a 6-target WESL curved-ripple shader hero card,
//! and a concentric floating pill navigation bar.

pub mod avatars;
pub mod dock;
pub mod icons;
pub mod sections;
pub mod shaders;

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{Overflow, Scroll};
use nativeview_ui::nativeview_svg::SvgPicture;
use nativeview_ui::{
    AvatarGroup, AvatarItem, Icon, IconSize, IconSource, IconTile, IconTileTone, IndicatorBadge,
    IndicatorTone, Theme, use_theme,
};
use nativeview_view::{
    AnyView, IntoAnyView, Node, SafeArea, SafeAreaEdges, Text, table_effect, use_safe_area_insets,
};

/// Active tab of the concentric floating bottom navigation bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavTab {
    /// Primary home feed with presence strip, live hero card, and active topics.
    Home,
    /// Direct mentions and audio room invitations.
    Inbox,
}

#[derive(Clone, Copy)]
pub(crate) struct PersonEntry {
    pub slug: &'static str,
    pub name: &'static str,
    pub ring_color: ColorRgba,
    pub online: bool,
}

pub(crate) const PEOPLE: [PersonEntry; 5] = [
    PersonEntry {
        slug: "ines",
        name: "Ines",
        ring_color: ColorRgba::rgb(0x3B, 0x8B, 0xF6),
        online: true,
    },
    PersonEntry {
        slug: "theo",
        name: "Theo",
        ring_color: ColorRgba::rgb(0x3B, 0x8B, 0xF6),
        online: false,
    },
    PersonEntry {
        slug: "kai",
        name: "Kai",
        ring_color: ColorRgba::rgb(0x3B, 0x8B, 0xF6),
        online: false,
    },
    PersonEntry {
        slug: "noah",
        name: "Noah",
        ring_color: ColorRgba::rgb(0x4A, 0xD3, 0x82),
        online: false,
    },
    PersonEntry {
        slug: "sara",
        name: "Sara",
        ring_color: ColorRgba::rgb(0x56, 0xB4, 0xFA),
        online: false,
    },
];

#[derive(Clone, Copy)]
pub(crate) struct TopicEntry {
    pub slug: &'static str,
    pub title: &'static str,
    pub sender: &'static str,
    pub preview: &'static str,
    pub detail: &'static str,
    pub tone: IconTileTone,
    pub icon: fn() -> SvgPicture,
    pub person_idx: usize,
}

pub(crate) const TOPICS: [TopicEntry; 4] = [
    TopicEntry {
        slug: "halden-website",
        title: "halden-website",
        sender: "Theo",
        preview: "Option B feels much cleaner across the hero.",
        detail: "Updated concentric pill radii and cutout spacing for final sign-off.",
        tone: IconTileTone::Purple,
        icon: icons::globe,
        person_idx: 1,
    },
    TopicEntry {
        slug: "orbit-launch",
        title: "orbit-launch",
        sender: "Kai",
        preview: "Motion pass ready for review",
        detail: "Spring transitions and Reduced Motion snap paths verified across all hosts.",
        tone: IconTileTone::Orange,
        icon: icons::video,
        person_idx: 2,
    },
    TopicEntry {
        slug: "studio-ops",
        title: "studio-ops",
        sender: "Ines",
        preview: "Crit moved to 3pm",
        detail: "Design review shifted to Studio B with the live room stream pinned.",
        tone: IconTileTone::Green,
        icon: icons::lock,
        person_idx: 0,
    },
    TopicEntry {
        slug: "design-system",
        title: "design-system",
        sender: "Noah",
        preview: "Concentric nav primitives shipped",
        detail: "Shared cutout masks, rounded-dash borders, and squircle tiles live on main.",
        tone: IconTileTone::Blue,
        icon: icons::compass_outline,
        person_idx: 3,
    },
];

#[derive(Clone, Copy)]
pub(crate) struct InboxEntry {
    pub title: &'static str,
    pub preview: &'static str,
    pub tone: IconTileTone,
    pub icon: fn() -> SvgPicture,
}

pub(crate) const INBOX_ITEMS: [InboxEntry; 3] = [
    InboxEntry {
        title: "Ines mentioned you in #halden-website",
        preview: "Can we double-check the bell stroke cutout in dark mode?",
        tone: IconTileTone::Purple,
        icon: icons::globe,
    },
    InboxEntry {
        title: "Theo invited you to Brand refresh review",
        preview: "Live audio room started 4m ago · 4 participants",
        tone: IconTileTone::Blue,
        icon: icons::headphones,
    },
    InboxEntry {
        title: "Kai shared a cut in #orbit-launch",
        preview: "0:28 spring motion walkthrough ready for comments",
        tone: IconTileTone::Orange,
        icon: icons::video,
    },
];

#[derive(Clone, Copy)]
pub(crate) struct ScreenPalette {
    pub canvas: ColorRgba,
    pub card: ColorRgba,
    pub card_border: ColorRgba,
    pub divider: ColorRgba,
    pub ink: ColorRgba,
    pub ink_secondary: ColorRgba,
    pub muted: ColorRgba,
    pub accent_ink: ColorRgba,
}

pub(crate) const fn palette(theme: &Theme) -> ScreenPalette {
    let dark = theme.is_dark();
    let hc = theme.is_high_contrast();
    if dark {
        ScreenPalette {
            canvas: if hc { ColorRgba::rgb(0x06, 0x07, 0x0A) } else { ColorRgba::rgb(0x0D, 0x0E, 0x12) },
            card: if hc { ColorRgba::rgb(0x11, 0x13, 0x1A) } else { ColorRgba::rgb(0x16, 0x18, 0x1F) },
            card_border: ColorRgba::rgba(0xFF, 0xFF, 0xFF, if hc { 96 } else { 20 }),
            divider: ColorRgba::rgba(0xFF, 0xFF, 0xFF, if hc { 72 } else { 16 }),
            ink: if hc { ColorRgba::WHITE } else { ColorRgba::rgb(0xF5, 0xF6, 0xFA) },
            ink_secondary: if hc { ColorRgba::rgb(0xE2, 0xE6, 0xF0) } else { ColorRgba::rgb(0xD0, 0xD4, 0xDF) },
            muted: if hc { ColorRgba::rgb(0xC4, 0xCA, 0xD6) } else { ColorRgba::rgb(0x96, 0x9D, 0xAC) },
            accent_ink: if hc { ColorRgba::rgb(0x93, 0xC5, 0xFD) } else { ColorRgba::rgb(0x6C, 0xB0, 0xFF) },
        }
    } else {
        ScreenPalette {
            canvas: ColorRgba::rgb(0xF7, 0xF8, 0xFA),
            card: ColorRgba::WHITE,
            card_border: ColorRgba::rgba(0x0F, 0x17, 0x2A, if hc { 92 } else { 14 }),
            divider: ColorRgba::rgba(0x0F, 0x17, 0x2A, if hc { 78 } else { 15 }),
            ink: if hc { ColorRgba::rgb(0x09, 0x0A, 0x0D) } else { ColorRgba::rgb(0x14, 0x15, 0x19) },
            ink_secondary: if hc { ColorRgba::rgb(0x18, 0x1A, 0x20) } else { ColorRgba::rgb(0x2C, 0x2E, 0x34) },
            muted: if hc { ColorRgba::rgb(0x3F, 0x44, 0x50) } else { ColorRgba::rgb(0x5E, 0x64, 0x72) },
            accent_ink: if hc { ColorRgba::rgb(0x10, 0x45, 0xA8) } else { ColorRgba::rgb(0x1D, 0x5E, 0xD4) },
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MobileCraftState {
    pub active_tab: LocalSignal<NavTab>,
    pub search_open: LocalSignal<bool>,
    pub search_query: LocalSignal<String>,
    pub search_gen: LocalSignal<u32>,
    pub unread_notifications: LocalSignal<u32>,
    pub notif_banner_open: LocalSignal<bool>,
    pub invited: LocalSignal<bool>,
    pub focused_person: LocalSignal<Option<usize>>,
    pub joined_live: LocalSignal<bool>,
    pub mic_muted: LocalSignal<bool>,
    pub selected_topic: LocalSignal<Option<usize>>,
    pub buzzing_mask: LocalSignal<u8>,
    pub composed_topic: LocalSignal<bool>,
    pub scroll_top_seq: LocalSignal<u32>,
}

impl MobileCraftState {
    pub(crate) fn new() -> Self {
        Self {
            active_tab: LocalSignal::new(NavTab::Home),
            search_open: LocalSignal::new(false),
            search_query: LocalSignal::new(String::new()),
            search_gen: LocalSignal::new(0),
            unread_notifications: LocalSignal::new(2),
            notif_banner_open: LocalSignal::new(false),
            invited: LocalSignal::new(false),
            focused_person: LocalSignal::new(None),
            joined_live: LocalSignal::new(false),
            mic_muted: LocalSignal::new(false),
            selected_topic: LocalSignal::new(None),
            // Topics 0 (`halden-website`) and 1 (`orbit-launch`) start buzzing -> "2 topics..."
            buzzing_mask: LocalSignal::new(0b0011),
            composed_topic: LocalSignal::new(false),
            scroll_top_seq: LocalSignal::new(0),
        }
    }

    pub(crate) fn buzzing_count(self) -> u32 {
        self.buzzing_mask.get().count_ones()
    }

    pub(crate) fn toggle_search(self) {
        let next = !self.search_open.peek();
        self.search_open.set(next);
        if next {
            self.notif_banner_open.set(false);
        } else {
            self.clear_search_query();
        }
    }

    pub(crate) fn close_search(self) {
        self.search_open.set(false);
        self.clear_search_query();
    }

    fn clear_search_query(self) {
        if !self.search_query.peek().is_empty() {
            self.search_query.set(String::new());
            self.search_gen
                .set(self.search_gen.peek().wrapping_add(1));
        }
    }

    pub(crate) fn toggle_notifications(self) {
        let opening = !self.notif_banner_open.peek();
        self.notif_banner_open.set(opening);
        if opening {
            self.search_open.set(false);
            if self.unread_notifications.peek() > 0 {
                self.unread_notifications.set(0);
            }
        }
    }

    pub(crate) fn toggle_person(self, idx: usize) {
        let next = if self.focused_person.peek() == Some(idx) {
            None
        } else {
            Some(idx)
        };
        self.focused_person.set(next);
        if next.is_some() {
            self.active_tab.set(NavTab::Home);
        }
    }

    pub(crate) fn open_topic(self, idx: usize) {
        let toggled = if self.selected_topic.peek() == Some(idx) {
            None
        } else {
            Some(idx)
        };
        self.selected_topic.set(toggled);
        let mask = self.buzzing_mask.peek();
        let bit = 1_u8 << idx;
        if mask & bit != 0 {
            self.buzzing_mask.set(mask & !bit);
        }
    }

    pub(crate) fn toggle_compose(self) {
        let next = !self.composed_topic.peek();
        self.composed_topic.set(next);
        self.active_tab.set(NavTab::Home);
        let mask = self.buzzing_mask.peek();
        let bit = 1_u8 << 3;
        self.buzzing_mask
            .set(if next { mask | bit } else { mask & !bit });
    }
}

pub(crate) fn buzzing_headline(count: u32) -> String {
    match count {
        0 => "All caught up today".to_owned(),
        1 => "1 topic is buzzing today".to_owned(),
        n => format!("{n} topics are buzzing today"),
    }
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let (h, n) = (haystack.as_bytes(), needle.as_bytes());
    n.is_empty() || h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

pub(crate) fn topic_matches(topic: &TopicEntry, focused_person: Option<usize>, query: &str) -> bool {
    if let Some(person_idx) = focused_person
        && topic.person_idx != person_idx
    {
        return false;
    }
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    contains_ignore_ascii_case(topic.title, q)
        || contains_ignore_ascii_case(topic.sender, q)
        || contains_ignore_ascii_case(topic.preview, q)
}

pub(crate) fn portrait_picture(idx: usize) -> SvgPicture {
    match idx {
        0 => avatars::avatar_ines(),
        1 => avatars::avatar_theo(),
        2 => avatars::avatar_kai(),
        3 => avatars::avatar_noah(),
        _ => avatars::avatar_sara(),
    }
}

pub(crate) fn portrait_view(idx: usize) -> AnyView {
    Icon::builder()
        .icon(IconSource::from(portrait_picture(idx)))
        .size(IconSize::Px(64.0))
        .nv_style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
        .build()
        .into_any_view()
}

/// Compact static zero-timer, zero-GPU-shader miniature preview for the `/demos` catalog grid.
#[must_use]
pub fn preview() -> AnyView {
    let mini_card = Node::new()
        .style(
            TypedStyle::col()
                .width_pct(100.0)
                .padding_xy(12.0, 11.0)
                .gap(7.0)
                .radius(16.0)
                .squircle()
                .linear_gradient(
                    145.0,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgb(0x18, 0x52, 0xD6)),
                        GradientStop::new(0.55, ColorRgba::rgb(0x1D, 0x5F, 0xE0)),
                        GradientStop::new(1.0, ColorRgba::rgb(0x22, 0x68, 0xE8)),
                    ],
                ),
        )
        .children((
            Node::new()
                .style(
                    TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .gap(5.0)
                        .padding_xy(7.0, 3.0)
                        .radius(999.0)
                        .bg(ColorRgba::rgba(0x09, 0x16, 0x3A, 82))
                        .border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, 58)),
                )
                .children((
                    IndicatorBadge::builder()
                        .tone(IndicatorTone::Custom(ColorRgba::rgb(0x3C, 0xF2, 0x8E)))
                        .size(5.5)
                        .build(),
                    Text("Live now").style(
                        TypedStyle::new()
                            .font_size(9.5)
                            .font_weight(600)
                            .color(ColorRgba::WHITE),
                    ),
                )),
            Text("Brand refresh review").style(
                TypedStyle::new()
                    .font_size(12.5)
                    .font_weight(600)
                    .color(ColorRgba::WHITE),
            ),
            AvatarGroup::builder()
                .items(vec![
                    AvatarItem::new("Theo").picture(|| portrait_view(1)),
                    AvatarItem::new("Ines").picture(|| portrait_view(0)),
                    AvatarItem::new("Kai").picture(|| portrait_view(2)),
                ])
                .max(4)
                .extra_count(1)
                .size(22.0)
                .overlap_ratio(0.26)
                .cutout_gap(1.8)
                .inset_ring(false)
                .overflow_bg(ColorRgba::rgb(0x14, 0x14, 0x16))
                .overflow_color(ColorRgba::WHITE)
                .build(),
        ));

    let mini_topics = Node::new()
        .style(
            TypedStyle::row()
                .width_pct(100.0)
                .padding_xy(10.0, 8.0)
                .gap(9.0)
                .align_items(FlexAlign::Center)
                .radius(14.0)
                .squircle()
                .bg(ColorRgba::WHITE)
                .border(1.0, ColorRgba::rgba(0x0F, 0x17, 0x2A, 14)),
        )
        .children((
            IconTile::builder()
                .icon(IconSource::from(icons::globe()))
                .tone(IconTileTone::Purple)
                .size(28.0)
                .build(),
            Node::new().style(TypedStyle::col().gap(1.0)).children((
                Text("halden-website").style(
                    TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(600)
                        .color(ColorRgba::rgb(0x14, 0x15, 0x19)),
                ),
                Text("Theo: Option B feels cleaner").style(
                    TypedStyle::new()
                        .font_size(9.5)
                        .color(ColorRgba::rgb(0x5E, 0x64, 0x72)),
                ),
            )),
        ));

    Node::new()
        .test_id("mobile-craft-preview")
        .style(
            TypedStyle::col()
                .width_pct(100.0)
                .height_pct(100.0)
                .min_height_px(172.0)
                .padding(12.0)
                .gap(8.0)
                .radius(14.0)
                .bg(ColorRgba::rgb(0xF7, 0xF8, 0xFA))
                .overflow_clip(),
        )
        .children((mini_card, mini_topics))
        .into_any_view()
}

/// Full interactive Mobile Craft workspace screen view.
#[must_use]
pub fn view() -> AnyView {
    let state = MobileCraftState::new();

    let scroll_body = Node::new()
        .with(table_effect(move || state.scroll_top_seq.get(), |tx, node, &seq| {
            if seq > 0 {
                tx.edit::<Scroll>(node).requested_scroll_y(Some(0.0)).requested_scroll_seq(seq);
            }
        }))
        .style(move || {
            let safe = use_safe_area_insets();
            TypedStyle::col()
                .width_pct(100.0)
                .flex_1()
                .min_height_px(0.0)
                .overflow_y(Overflow::Auto)
                .padding_bottom(128.0 + safe.bottom)
        })
        .children((
            sections::top_bar(state),
            sections::interactive_bars(state),
            sections::greeting(state),
            sections::presence_strip(state),
            Node::new()
                .style(
                    TypedStyle::col()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .padding_x(20.0)
                        .padding_top(10.0)
                        .gap(14.0),
                )
                .children((
                    sections::live_hero_card(state),
                    sections::topics_card(state),
                )),
        ));

    let screen = Node::new()
        .test_id("mobile-craft-screen")
        .style(move || {
            TypedStyle::col()
                .position_relative()
                .width_pct(100.0)
                .max_width_px(430.0)
                .height_pct(100.0)
                .bg(palette(&use_theme()).canvas)
                .overflow_clip()
        })
        .children((scroll_body, dock::floating_bottom_dock(state)));

    SafeArea::new()
        .edges(SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL)
        .nv_style(move || {
            Some(
                TypedStyle::col()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .align_items(FlexAlign::Center)
                    .bg(palette(&use_theme()).canvas),
            )
        })
        .child(screen)
        .into_any_view()
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_shader::Shader;
    use nativeview_tables::tables::register_core_tables;
    use nativeview_view::ReactiveSurface;

    use super::*;

    #[test]
    fn buzzing_headline_and_topic_filters_work() {
        assert_eq!(buzzing_headline(0), "All caught up today");
        assert_eq!(buzzing_headline(1), "1 topic is buzzing today");
        assert_eq!(buzzing_headline(2), "2 topics are buzzing today");
        assert!(topic_matches(&TOPICS[0], None, ""));
        assert!(topic_matches(&TOPICS[0], Some(1), "theo"));
        assert!(!topic_matches(&TOPICS[0], Some(0), ""));
        assert!(topic_matches(&TOPICS[1], None, "MOTION"));
        assert!(!topic_matches(&TOPICS[2], None, "halden"));
    }

    #[test]
    fn interactive_state_transitions_update_counts_and_toggles() {
        let _store = ReactiveSurface::render_to_store(|| {
            let s = MobileCraftState::new();
            assert_eq!(s.buzzing_count(), 2);
            assert_eq!(s.unread_notifications.peek(), 2);

            s.toggle_notifications();
            assert_eq!(s.unread_notifications.peek(), 0);
            assert!(s.notif_banner_open.peek());

            s.open_topic(0);
            assert_eq!(s.selected_topic.peek(), Some(0));
            assert_eq!(s.buzzing_count(), 1);

            s.toggle_compose();
            assert!(s.composed_topic.peek());
            assert_eq!(s.buzzing_count(), 2);

            s.toggle_person(1);
            assert_eq!(s.focused_person.peek(), Some(1));
            s.toggle_person(1);
            assert_eq!(s.focused_person.peek(), None);
            Node::new()
        });
    }

    #[test]
    fn preview_is_shader_free_and_view_mounts_ripple_shader() {
        register_core_tables();
        let mut p = ReactiveSurface::new(SurfaceId::from_raw_or_null(301), preview);
        p.reconcile(FrameId(1));
        assert!(p.store().live_nodes().count() > 8);
        assert_eq!(
            p.store()
                .live_nodes()
                .filter(|&id| p.store().has::<Shader>(id))
                .count(),
            0
        );

        let mut live = ReactiveSurface::new(SurfaceId::from_raw_or_null(302), view);
        live.reconcile(FrameId(1));
        assert!(live.store().live_nodes().count() > 40);
        assert!(
            live.store()
                .live_nodes()
                .any(|id| live.store().has::<Shader>(id)),
            "live mobile_craft view must mount RippleCardShader"
        );
    }

    #[test]
    fn screen_palette_meets_wcag_aa_across_all_polarities() {
        for theme in [
            Theme::LIGHT,
            Theme::DARK,
            Theme::HIGH_CONTRAST_LIGHT,
            Theme::HIGH_CONTRAST_DARK,
        ] {
            let p = palette(&theme);
            for bg in [p.canvas, p.card] {
                assert!(nativeview_ui::wcag_contrast(p.ink, bg) >= 4.5, "{:?} ink", theme.polarity);
                assert!(nativeview_ui::wcag_contrast(p.ink_secondary, bg) >= 4.5, "{:?} secondary", theme.polarity);
                assert!(nativeview_ui::wcag_contrast(p.muted, bg) >= 4.5, "{:?} muted", theme.polarity);
                assert!(nativeview_ui::wcag_contrast(p.accent_ink, bg) >= 4.5, "{:?} accent", theme.polarity);
            }
        }
    }
}
