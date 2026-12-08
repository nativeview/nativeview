//! Syntax-highlighted Rust signature renderer with clickable workspace API type cross-references
//! and Rust standard library links (`Option`, `Result`, primitives, etc.).

use nativeview_mdx::MdxTokenKind;
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, Display, OverflowWrap, TextDecoration, WhiteSpace};
use nativeview_ui::{link_href_modifier, use_theme, with_subtle_nav_states};
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, component};

use crate::render::code_block::highlight_with_ambient_highlighter;
use crate::render::{focusable_mod, html_data_attrs, html_hard_nav_mod};
use crate::state::{navigate_to_target, use_docs_state};
use crate::theme::syntax_color;

/// Syntax-highlighted Rust declaration box used for item signatures, members, and hover cards.
///
/// Resolves workspace types (`Struct`, `Enum`, `Trait`, `TypeAlias`) inside the signature to
/// embedded `/docs/api/...` links and Rust stdlib types/primitives (`Option`, `Result`, `u64`,
/// `bool`, ...) to `doc.rust-lang.org/std/...`.
#[component]
pub(crate) fn ApiSignatureView(
    signature: String,
    #[prop(default = false)] compact: bool,
) -> impl View {
    let state = use_docs_state();

    Match::new(
        move || {
            let rev = state.signals.api_index_rev().get();
            let active_cr = state.active_content_route().unwrap_or_default();
            (rev, active_cr)
        },
        move |(_, active_cr): &(u64, String)| {
            let lines = highlight_with_ambient_highlighter(Some("rust"), &signature, &[]);
            let preferred_crate: Option<String> = state.with_untracked(|s| {
                s.api_index
                    .preferred_crate_for_route(active_cr)
                    .map(str::to_owned)
            });

            let line_views: Vec<AnyView> = lines
                .into_iter()
                .map(|line| {
                    let mut spans: Vec<AnyView> = Vec::with_capacity(line.tokens.len());
                    for span in line.tokens {
                        let kind = span.kind;
                        if matches!(kind, MdxTokenKind::TypeName | MdxTokenKind::Plain) {
                            for (seg, is_ident) in split_ident_segments(&span.text) {
                                if is_ident {
                                    spans.push(render_ident_segment(
                                        state,
                                        seg,
                                        kind,
                                        compact,
                                        preferred_crate.as_deref(),
                                        active_cr,
                                    ));
                                } else {
                                    spans.push(render_plain_span(seg.to_owned(), kind, compact));
                                }
                            }
                        } else {
                            spans.push(render_plain_span(span.text, kind, compact));
                        }
                    }

                    AnyView::new(
                        Node::new()
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .display(Display::Block)
                                    .width_pct(100.0)
                                    .min_width_px(0.0)
                                    .overflow_wrap(OverflowWrap::BreakWord)
                                    .line_height_ratio(theme.typography.code.line_height)
                            })
                            .children(spans),
                    )
                })
                .collect();

            Node::new()
                .aria(AriaProps::new().role(AriaRole::CodeBlock))
                .style(move || {
                    let theme = use_theme();
                    let (px, py, radius) = if compact {
                        (10.0, 7.0, 6.0)
                    } else {
                        (14.0, 11.0, 8.0)
                    };
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_col()
                        .padding_xy(px, py)
                        .radius(radius)
                        .bg(theme.surface.sunken)
                        .border(1.0, theme.border.default)
                })
                .children(line_views)
        },
    )
}

fn render_plain_span(text: String, kind: MdxTokenKind, compact: bool) -> AnyView {
    AnyView::new(Text(text).style(move || {
        let theme = use_theme();
        let fs = if compact {
            theme.typography.label.size
        } else {
            theme.typography.code.size
        };
        TypedStyle::new()
            .display(Display::Inline)
            .font_size(fs)
            .font_family(theme.typography.code.family.css())
            .white_space(WhiteSpace::PreWrap)
            .color(syntax_color(&theme.syntax, kind))
    }))
}

fn render_ident_segment(
    state: crate::state::DocsState,
    ident: &str,
    kind: MdxTokenKind,
    compact: bool,
    preferred_crate: Option<&str>,
    active_content_route: &str,
) -> AnyView {
    // 1. Workspace API type cross-reference (`Struct`, `Enum`, `Trait`, `TypeAlias`).
    let workspace_match = state.with_untracked(|s| {
        s.api_index
            .resolve_type_reference(ident, preferred_crate)
            .filter(|link| link.route != active_content_route)
            .map(|link| {
                let target_route = s.config.docs_route_for_content(&link.route);
                let href = s.config.resolve_href(target_route.as_str());
                let label = format!("{} — {}", link.display_path, link.item.kind.label());
                (target_route, href, link.display_path, label)
            })
    });
    if let Some((target_route, href, display_path, label)) = workspace_match {
        let text = ident.to_owned();
        return AnyView::new(
            Node::new()
                .test_id("docs-api-sig-link")
                .aria(AriaProps::new().role(AriaRole::Link).label(label))
                .with(focusable_mod())
                .with(link_href_modifier(href))
                .with(html_data_attrs(vec![("api-symbol".to_owned(), display_path)]))
                .style(move || {
                    let theme = use_theme();
                    let fs = if compact {
                        theme.typography.label.size
                    } else {
                        theme.typography.code.size
                    };
                    with_subtle_nav_states(
                        TypedStyle::new()
                            .display(Display::Inline)
                            .font_size(fs)
                            .font_family(theme.typography.code.family.css())
                            .white_space(WhiteSpace::PreWrap)
                            .color(syntax_color(&theme.syntax, kind))
                            .radius(3.0)
                            .text_decoration(TextDecoration::UNDERLINE),
                        &theme,
                        false,
                    )
                })
                .on_press(move |_| {
                    navigate_to_target(state, Some(target_route.clone()), None);
                })
                .child(Text(text).style(move || {
                    let theme = use_theme();
                    let fs = if compact {
                        theme.typography.label.size
                    } else {
                        theme.typography.code.size
                    };
                    TypedStyle::new()
                        .display(Display::Inline)
                        .font_size(fs)
                        .font_family(theme.typography.code.family.css())
                        .white_space(WhiteSpace::PreWrap)
                        .text_decoration(TextDecoration::UNDERLINE)
                        .color(syntax_color(&theme.syntax, kind))
                })),
        );
    }

    // 2. Rust standard library types and primitives (`Option`, `Result`, `u64`, `bool`, ...).
    let allow_std = kind == MdxTokenKind::TypeName
        || ident.as_bytes().first().is_some_and(u8::is_ascii_uppercase);
    if allow_std && let Some(std_url) = rust_std_doc_url(ident) {
        let text = ident.to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        let ext_url = std_url;
        return AnyView::new(
            Node::new()
                .test_id("docs-api-sig-std-link")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Link)
                        .label(format!("std::{ident} — Rust standard library")),
                )
                .with(focusable_mod())
                .with(link_href_modifier(std_url.to_owned()))
                .with(html_hard_nav_mod(true))
                .style(move || {
                    let theme = use_theme();
                    let fs = if compact {
                        theme.typography.label.size
                    } else {
                        theme.typography.code.size
                    };
                    TypedStyle::new()
                        .display(Display::Inline)
                        .font_size(fs)
                        .font_family(theme.typography.code.family.css())
                        .white_space(WhiteSpace::PreWrap)
                        .color(syntax_color(&theme.syntax, kind))
                        .radius(3.0)
                        .on_hover_with(|p| {
                            p.bg(theme.surface.subtle)
                                .text_decoration(TextDecoration::UNDERLINE)
                        })
                })
                .on_press(move |_| {
                    #[cfg(not(target_arch = "wasm32"))]
                    nativeview_ui::open_external_url(ext_url);
                })
                .child(Text(text).style(move || {
                    let theme = use_theme();
                    let fs = if compact {
                        theme.typography.label.size
                    } else {
                        theme.typography.code.size
                    };
                    TypedStyle::new()
                        .display(Display::Inline)
                        .font_size(fs)
                        .font_family(theme.typography.code.family.css())
                        .white_space(WhiteSpace::PreWrap)
                        .color(syntax_color(&theme.syntax, kind))
                })),
        );
    }

    render_plain_span(ident.to_owned(), kind, compact)
}

fn split_ident_segments(s: &str) -> Vec<(&str, bool)> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let is_start = bytes[i].is_ascii_alphabetic() || bytes[i] == b'_';
        if is_start {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push((&s[start..i], true));
        } else {
            let start = i;
            i += 1;
            while i < bytes.len() && !(bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
                i += 1;
            }
            out.push((&s[start..i], false));
        }
    }
    out
}

/// Official `doc.rust-lang.org/std` URL for common Rust primitives and standard-library types.
pub(crate) fn rust_std_doc_url(ident: &str) -> Option<&'static str> {
    Some(match ident {
        "bool" => "https://doc.rust-lang.org/std/primitive.bool.html",
        "char" => "https://doc.rust-lang.org/std/primitive.char.html",
        "str" => "https://doc.rust-lang.org/std/primitive.str.html",
        "u8" => "https://doc.rust-lang.org/std/primitive.u8.html",
        "u16" => "https://doc.rust-lang.org/std/primitive.u16.html",
        "u32" => "https://doc.rust-lang.org/std/primitive.u32.html",
        "u64" => "https://doc.rust-lang.org/std/primitive.u64.html",
        "u128" => "https://doc.rust-lang.org/std/primitive.u128.html",
        "usize" => "https://doc.rust-lang.org/std/primitive.usize.html",
        "i8" => "https://doc.rust-lang.org/std/primitive.i8.html",
        "i16" => "https://doc.rust-lang.org/std/primitive.i16.html",
        "i32" => "https://doc.rust-lang.org/std/primitive.i32.html",
        "i64" => "https://doc.rust-lang.org/std/primitive.i64.html",
        "i128" => "https://doc.rust-lang.org/std/primitive.i128.html",
        "isize" => "https://doc.rust-lang.org/std/primitive.isize.html",
        "f32" => "https://doc.rust-lang.org/std/primitive.f32.html",
        "f64" => "https://doc.rust-lang.org/std/primitive.f64.html",
        "Option" => "https://doc.rust-lang.org/std/option/enum.Option.html",
        "Result" => "https://doc.rust-lang.org/std/result/enum.Result.html",
        "Vec" => "https://doc.rust-lang.org/std/vec/struct.Vec.html",
        "String" => "https://doc.rust-lang.org/std/string/struct.String.html",
        "Arc" => "https://doc.rust-lang.org/std/sync/struct.Arc.html",
        "Rc" => "https://doc.rust-lang.org/std/rc/struct.Rc.html",
        "Box" => "https://doc.rust-lang.org/std/boxed/struct.Box.html",
        "Cow" => "https://doc.rust-lang.org/std/borrow/enum.Cow.html",
        "Path" => "https://doc.rust-lang.org/std/path/struct.Path.html",
        "PathBuf" => "https://doc.rust-lang.org/std/path/struct.PathBuf.html",
        "Duration" => "https://doc.rust-lang.org/std/time/struct.Duration.html",
        "BTreeMap" => "https://doc.rust-lang.org/std/collections/struct.BTreeMap.html",
        "BTreeSet" => "https://doc.rust-lang.org/std/collections/struct.BTreeSet.html",
        "HashMap" => "https://doc.rust-lang.org/std/collections/struct.HashMap.html",
        "HashSet" => "https://doc.rust-lang.org/std/collections/struct.HashSet.html",
        "Pin" => "https://doc.rust-lang.org/std/pin/struct.Pin.html",
        "Future" => "https://doc.rust-lang.org/std/future/trait.Future.html",
        "Send" => "https://doc.rust-lang.org/std/marker/trait.Send.html",
        "Sync" => "https://doc.rust-lang.org/std/marker/trait.Sync.html",
        "Clone" => "https://doc.rust-lang.org/std/clone/trait.Clone.html",
        "Copy" => "https://doc.rust-lang.org/std/marker/trait.Copy.html",
        "Debug" => "https://doc.rust-lang.org/std/fmt/trait.Debug.html",
        "Display" => "https://doc.rust-lang.org/std/fmt/trait.Display.html",
        "Default" => "https://doc.rust-lang.org/std/default/trait.Default.html",
        "Error" => "https://doc.rust-lang.org/std/error/trait.Error.html",
        _ => return None,
    })
}
