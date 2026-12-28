//! Device handoff: [`QrMatrix`] (a QR Code as a module grid and one SVG path), [`QrCodeView`]
//! (the code as a crisp vector on a light plate), and [`DeviceHandoffQr`] (a "Try on phone"
//! popover opening the current page's public URL on another device).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_svg::SvgPicture;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, CursorKind, OverflowWrap, TextAlign};
use nativeview_ui::{use_theme, Icon, IconSize, IconSource};
use nativeview_view::{component, AnyView, AriaProps, Node, Show, Text, View};
use qrcodegen::{QrCode, QrCodeEcc};

use crate::primitives::{Popover, PopoverPlacement};
use crate::render::focusable_mod;
use crate::shell::icons;
use crate::state::{use_docs_state, DocsState};
use crate::tokens::{control, icon, icon_group_hover, row_radius, surface, text};

/// Light modules around the code: the quiet zone ISO/IEC 18004 requires.
const QUIET_MODULES: usize = 4;

/// A QR Code's module grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    size: usize,
    dark: Vec<bool>,
}

impl QrMatrix {
    /// Encodes `text` with medium (~15 %) error correction; `None` when it exceeds a QR Code's
    /// capacity.
    #[must_use]
    pub fn encode(text: &str) -> Option<Self> {
        let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
        let size = usize::try_from(code.size()).ok()?;
        let side = code.size();
        let dark = (0..side).flat_map(|y| (0..side).map(move |x| (x, y))).map(|(x, y)| code.get_module(x, y)).collect();
        Some(Self { size, dark })
    }

    /// Modules per side.
    #[must_use]
    pub const fn size(&self) -> usize {
        self.size
    }

    /// Whether module (`x`, `y`) is dark (out of range is light).
    #[must_use]
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.dark[y * self.size + x]
    }

    /// Modules per side including the quiet zone (the [`Self::svg_path`] view box side).
    #[must_use]
    pub const fn view_size(&self) -> usize {
        self.size + 2 * QUIET_MODULES
    }

    /// One SVG path filling every dark module, one rectangle per horizontal run, in a
    /// [`Self::view_size`]-unit view box.
    #[must_use]
    pub fn svg_path(&self) -> String {
        use std::fmt::Write;
        let mut d = String::new();
        for y in 0..self.size {
            let mut x = 0;
            while x < self.size {
                if !self.is_dark(x, y) {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < self.size && self.is_dark(x, y) {
                    x += 1;
                }
                let _ = write!(d, "M{} {}h{}v1h-{}z", start + QUIET_MODULES, y + QUIET_MODULES, x - start, x - start);
            }
        }
        d
    }
}

/// `matrix` (encoding `text`) `px` wide, dark modules on a white plate in every theme (scanners
/// need dark-on-light); the plate is the quiet zone.
fn qr_plate(matrix: &QrMatrix, text: &str, px: f32) -> Node {
    let side = matrix.view_size() as f32;
    let picture = SvgPicture::from_paths(side, side, &[matrix.svg_path().as_str()]);
    Node::new()
        .test_id("docs-qr-code")
        .aria(AriaProps::new().role(AriaRole::Image).label(format!("QR code for {text}")))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .radius(row_radius(&theme) + 4.0)
                .bg(ColorRgba::WHITE)
                .border(1.0, theme.border.subtle)
                .overflow_clip()
                .flex_shrink(0.0)
        })
        .child(
            Icon::new(IconSource::Picture { picture, mirror_rtl: false })
                .size(IconSize::Px(px))
                .nv_style(|| Some(TypedStyle::new().color(ColorRgba::BLACK))),
        )
}

/// A one-line notice in place of a code `text` does not fit in.
fn too_long_notice(message: &'static str) -> Node {
    Node::new().test_id("docs-qr-too-long").child(Text(message).style(|| {
        let theme = use_theme();
        text(theme.typography.label.size, 500, theme.text.secondary).text_align(TextAlign::Center)
    }))
}

/// `text` as a QR Code, `px` wide, dark modules on a white plate in every theme; a notice when
/// `text` exceeds a QR Code's capacity.
#[component]
pub fn QrCodeView(
    /// Encoded text (usually a URL).
    text: String,
    /// Side length in px.
    px: f32,
) -> impl View {
    match QrMatrix::encode(&text) {
        Some(matrix) => qr_plate(&matrix, &text, px),
        None => too_long_notice("Too long for a QR code."),
    }
}

/// `docs-handoff-copy` key of [`DocsState::copy_code`].
const COPY_LINK_KEY: &str = "docs-handoff-copy";

/// QR code, caption, and link of `url` with a copy action (the body of [`DeviceHandoffQr`]).
pub fn handoff_card(state: DocsState, url: String) -> Node {
    let copied = move || state.signals.copied_code_key().with(|k| k.as_deref() == Some(COPY_LINK_KEY));
    let copy_url = url.clone();
    let code = match QrMatrix::encode(&url) {
        Some(matrix) => Node::new()
            .style(TypedStyle::new().flex_col().align_items(FlexAlign::Center).gap(10.0))
            .child(qr_plate(&matrix, &url, 164.0))
            .child(Text("Scan to open this page on your phone").style(|| {
                let theme = use_theme();
                text(theme.typography.label.size, 500, theme.text.primary).text_align(TextAlign::Center)
            })),
        None => too_long_notice("This link is too long for a QR code. Copy it below."),
    };
    Node::new()
        .test_id("docs-handoff")
        .style(TypedStyle::new().width_pct(100.0).flex_col().align_items(FlexAlign::Center).gap(10.0))
        .child(code)
        .child(Text(url).style(|| {
            let theme = use_theme();
            text(theme.typography.caption.size, 400, theme.text.secondary)
                .font_family(theme.typography.code.family.css())
                .text_align(TextAlign::Center)
                .overflow_wrap(OverflowWrap::Anywhere)
        }))
        .child(
            Node::new()
                .test_id("docs-handoff-copy")
                .group()
                .aria(AriaProps::new().role(AriaRole::Button).label("Copy link"))
                .with(focusable_mod())
                .style(|| {
                    let theme = use_theme();
                    control(&theme, surface::elevated(&theme))
                        .width_pct(100.0)
                        .justify_content(FlexJustify::Center)
                        .padding_xy(8.0, 6.0)
                        .gap(6.0)
                })
                .on_press(move |_| {
                    state.copy_code(COPY_LINK_KEY, &copy_url);
                })
                .child(Show::new(copied, || icon(icons::CHECK, 13.0, |t| t.status.success.text)))
                .child(Show::new(move || !copied(), || {
                    icon_group_hover(icons::COPY, 13.0, |t| t.text.secondary, |t| t.text.primary)
                }))
                .child(Text(move || if copied() { "Copied" } else { "Copy link" }).style(|| {
                    let theme = use_theme();
                    let hover_fg = theme.text.primary;
                    text(theme.typography.label.size, 500, theme.text.secondary)
                        .on_group_hover_with(|p| p.color(hover_fg))
                })),
        )
}

/// The active page's public URL (`None` when the site has no [`crate::DocsSiteConfig::site_url`]).
#[must_use]
pub fn active_public_url(state: DocsState) -> Option<String> {
    state.with_untracked(|s| s.config.public_url(s.active_route.as_str()))
}

/// Formats a Native View Companion deep link (`nv://open?url=<percent-encoded>`) for `public_url`.
#[must_use]
pub fn companion_open_url(public_url: &str) -> String {
    percent_encode_nv_open("url", public_url)
}

/// Formats a Native View route handoff deep link (`nv://open?route=<percent-encoded>`) for `route`.
#[must_use]
pub fn companion_route_open_url(route: &str) -> String {
    let trimmed = route.trim();
    let normalized = if trimmed.starts_with('/') {
        trimmed.to_owned()
    } else {
        format!("/{trimmed}")
    };
    percent_encode_nv_open("route", &normalized)
}

fn percent_encode_nv_open(param: &str, value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(11 + param.len() + value.len() * 2);
    out.push_str("nv://open?");
    out.push_str(param);
    out.push('=');
    for &b in value.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

/// "Try on phone": a quiet button opening a QR code of the active page's public URL. Renders
/// nothing when the site has no public URL.
#[component]
pub fn DeviceHandoffQr(
    /// Test-id prefix (several may be mounted at once).
    id: String,
    /// Where the QR popover opens relative to its trigger.
    #[prop(default = PopoverPlacement::TopEnd)]
    placement: PopoverPlacement,
) -> impl View {
    let state = use_docs_state();
    if active_public_url(state).is_none() {
        return AnyView::empty();
    }
    let popover = Popover::new(id, "Open this page on your phone").width(|| 236.0).placement(placement);
    let open = popover.open_signal();
    let trigger = Node::new()
        .group()
        .style(move || {
            let theme = use_theme();
            let bg = if open.get() { theme.state.active } else { ColorRgba::TRANSPARENT };
            control(&theme, bg)
                .padding_xy(8.0, 4.0)
                .gap(6.0)
                .border(0.0, ColorRgba::TRANSPARENT)
                .justify_content(FlexJustify::Center)
                .cursor(CursorKind::Pointer)
        })
        .child(icon_group_hover(
            icons::SMARTPHONE,
            14.0,
            move |t| if open.get() { t.text.primary } else { t.text.secondary },
            |t| t.text.primary,
        ))
        .child(Text("Try on phone").style(move || {
            let theme = use_theme();
            let fg = if open.get() { theme.text.primary } else { theme.text.secondary };
            let hover_fg = theme.text.primary;
            text(theme.typography.label.size, 500, fg)
                .on_group_hover_with(|p| p.color(hover_fg))
        }));
    AnyView::new(popover.build(trigger, move || {
        active_public_url(state).map(|url| handoff_card(state, url))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_urls_into_a_square_grid_with_finder_patterns() {
        let m = QrMatrix::encode("https://nativeview.org/docs/modules/camera").expect("fits");
        assert_eq!(m.size() % 4, 1, "QR sides are 17 + 4·version");
        // The three 7×7 finder patterns have dark corners and a light separator ring.
        for (x, y) in [(0, 0), (m.size() - 7, 0), (0, m.size() - 7)] {
            assert!(m.is_dark(x, y) && m.is_dark(x + 6, y + 6) && !m.is_dark(x + 1, y + 1));
        }
        assert!(!m.is_dark(m.size(), 0));
    }

    #[test]
    fn svg_path_covers_exactly_the_dark_modules() {
        let m = QrMatrix::encode("nv").expect("fits");
        let path = m.svg_path();
        let dark = (0..m.size()).flat_map(|y| (0..m.size()).map(move |x| (x, y))).filter(|&(x, y)| m.is_dark(x, y)).count();
        let covered: usize = path
            .split('M')
            .filter(|s| !s.is_empty())
            .map(|run| run.split('h').nth(1).and_then(|w| w.split('v').next()).and_then(|w| w.parse::<usize>().ok()).expect("run width"))
            .sum();
        assert_eq!(covered, dark);
        assert!(path.starts_with(&format!("M{QUIET_MODULES} {QUIET_MODULES}h")), "rows start inside the quiet zone");
    }

    #[test]
    fn oversized_text_is_rejected() {
        assert!(QrMatrix::encode(&"x".repeat(5000)).is_none());
    }

    #[test]
    fn quiet_zone_is_four_light_modules() {
        let m = QrMatrix::encode("https://nativeview.org").expect("fits");
        assert_eq!(m.view_size(), m.size() + 8);
        let path = m.svg_path();
        let mut origins = path.split('M').filter(|s| !s.is_empty()).map(|run| {
            let mut xy = run.split(['h', ' ']).take(2).map(|n| n.parse::<usize>().expect("coordinate"));
            (xy.next().expect("x"), xy.next().expect("y"))
        });
        assert!(origins.all(|(x, y)| (4..m.size() + 4).contains(&x) && (4..m.size() + 4).contains(&y)));
    }

    #[test]
    fn companion_open_url_percent_encodes_public_url() {
        assert_eq!(
            companion_open_url("https://nativeview.org/docs/modules/camera"),
            "nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs%2Fmodules%2Fcamera"
        );
        assert_eq!(
            companion_open_url("https://nativeview.org/"),
            "nv://open?url=https%3A%2F%2Fnativeview.org%2F"
        );
    }
}
