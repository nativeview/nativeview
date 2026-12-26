//! Unified and split diff row renderers built on [`AttributedText`] and [`DiffSpan`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection};
use nativeview_interop::traits::UiDensity;
use nativeview_reactive::CopyProp;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::OverflowWrap;
use nativeview_view::{AnyView, For, IntoAnyView, Node, Show, Text, View};

use crate::components::primitives::{AttributedText, DiffSpan, DiffSpanKind};
use crate::theme::{use_theme, FontStack, Theme};

use crate::components::diff_view::engine::{DiffRow, DiffRowKind, InlineDiffSegment};
use crate::components::diff_view::state::{DiffViewHandle, DiffViewMode};

/// Computes the vertical row padding in logical pixels for a density override or active theme.
#[inline]
pub fn effective_row_pad_y(theme: &Theme, density: Option<UiDensity>) -> f32 {
    match density.unwrap_or(theme.density) {
        UiDensity::Compact => 1.5,
        UiDensity::Comfortable => 3.0,
        UiDensity::Spacious => 5.0,
    }
}

/// Renders one [`DiffRow`] reactively switching between [`DiffViewMode::Unified`] and
/// [`DiffViewMode::Split`].
pub fn render_diff_row(
    handle: DiffViewHandle,
    row: DiffRow,
    show_lines: CopyProp<bool>,
    density: CopyProp<Option<UiDensity>>,
) -> impl View {
    let row_u = row.clone();
    let row_s = row;

    Node::new()
        .style(TypedStyle::new().flex_direction(FlexDirection::Column))
        .child(Show::new(
            move || handle.mode() == DiffViewMode::Unified,
            move || render_unified_row(row_u.clone(), show_lines, density),
        ))
        .child(Show::new(
            move || handle.mode() == DiffViewMode::Split,
            move || render_split_row(row_s.clone(), show_lines, density),
        ))
}

fn render_unified_row(
    row: DiffRow,
    show_lines: CopyProp<bool>,
    density: CopyProp<Option<UiDensity>>,
) -> AnyView {
    match row.kind {
        DiffRowKind::Context => unified_line(
            row.old_line,
            row.new_line,
            " ",
            DiffSpanKind::Unchanged,
            row.old_text.unwrap_or_default(),
            Vec::new(),
            show_lines,
            density,
        )
        .into_any_view(),
        DiffRowKind::Removed => unified_line(
            row.old_line,
            None,
            "-",
            DiffSpanKind::Deleted,
            row.old_text.unwrap_or_default(),
            Vec::new(),
            show_lines,
            density,
        )
        .into_any_view(),
        DiffRowKind::Added => unified_line(
            None,
            row.new_line,
            "+",
            DiffSpanKind::Inserted,
            row.new_text.unwrap_or_default(),
            Vec::new(),
            show_lines,
            density,
        )
        .into_any_view(),
        DiffRowKind::Modified => Node::new()
            .style(TypedStyle::new().flex_direction(FlexDirection::Column))
            .child(unified_line(
                row.old_line,
                None,
                "-",
                DiffSpanKind::Deleted,
                row.old_text.unwrap_or_default(),
                row.old_segments,
                show_lines,
                density,
            ))
            .child(unified_line(
                None,
                row.new_line,
                "+",
                DiffSpanKind::Inserted,
                row.new_text.unwrap_or_default(),
                row.new_segments,
                show_lines,
                density,
            ))
            .into_any_view(),
    }
}

#[allow(clippy::too_many_arguments)]
fn unified_line(
    old_no: Option<usize>,
    new_no: Option<usize>,
    marker: &'static str,
    row_kind: DiffSpanKind,
    plain_text: String,
    segments: Vec<InlineDiffSegment>,
    show_lines: CopyProp<bool>,
    density: CopyProp<Option<UiDensity>>,
) -> impl View {
    let old_str = old_no.map_or_else(String::new, |n| n.to_string());
    let new_str = new_no.map_or_else(String::new, |n| n.to_string());
    let content = render_line_content(plain_text, segments, row_kind);

    Node::new()
        .data_slot("diff-unified-row")
        .style(move || {
            let t = use_theme();
            let py = effective_row_pad_y(&t, density.get());
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::FlexStart)
                .padding_xy(t.spacing.sm, py)
                .bg(row_bg(&t, row_kind))
                .gap(t.spacing.xs)
        })
        .child(Show::new(
            move || show_lines.get(),
            move || line_gutter(old_str.clone()),
        ))
        .child(Show::new(
            move || show_lines.get(),
            move || line_gutter(new_str.clone()),
        ))
        .child(sign_cell(marker, row_kind))
        .child(
            Node::new()
                .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                .child(content),
        )
}

fn render_split_row(
    row: DiffRow,
    show_lines: CopyProp<bool>,
    density: CopyProp<Option<UiDensity>>,
) -> impl View {
    let (left_kind, right_kind) = match row.kind {
        DiffRowKind::Context => (DiffSpanKind::Unchanged, DiffSpanKind::Unchanged),
        DiffRowKind::Removed => (DiffSpanKind::Deleted, DiffSpanKind::Unchanged),
        DiffRowKind::Added => (DiffSpanKind::Unchanged, DiffSpanKind::Inserted),
        DiffRowKind::Modified => (DiffSpanKind::Deleted, DiffSpanKind::Inserted),
    };
    let left_empty = row.old_line.is_none();
    let right_empty = row.new_line.is_none();

    let left_cell = split_cell(
        row.old_line,
        if row.kind == DiffRowKind::Removed || row.kind == DiffRowKind::Modified {
            "-"
        } else {
            " "
        },
        left_kind,
        left_empty,
        row.old_text.unwrap_or_default(),
        row.old_segments,
        show_lines,
        density,
        true,
    );
    let right_cell = split_cell(
        row.new_line,
        if row.kind == DiffRowKind::Added || row.kind == DiffRowKind::Modified {
            "+"
        } else {
            " "
        },
        right_kind,
        right_empty,
        row.new_text.unwrap_or_default(),
        row.new_segments,
        show_lines,
        density,
        false,
    );

    Node::new()
        .data_slot("diff-split-row")
        .style(TypedStyle::new().flex_direction(FlexDirection::Row))
        .child(left_cell)
        .child(right_cell)
}

#[allow(clippy::too_many_arguments)]
fn split_cell(
    line_no: Option<usize>,
    marker: &'static str,
    kind: DiffSpanKind,
    is_empty: bool,
    plain_text: String,
    segments: Vec<InlineDiffSegment>,
    show_lines: CopyProp<bool>,
    density: CopyProp<Option<UiDensity>>,
    has_right_divider: bool,
) -> impl View {
    let no_str = line_no.map_or_else(String::new, |n| n.to_string());
    let content = render_line_content(plain_text, segments, kind);

    Node::new()
        .style(move || {
            let t = use_theme();
            let py = effective_row_pad_y(&t, density.get());
            let bg = if is_empty {
                t.surface.sunken
            } else {
                row_bg(&t, kind)
            };
            let mut sb = TypedStyle::new()
                .width_pct(50.0)
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::FlexStart)
                .padding_xy(t.spacing.sm, py)
                .bg(bg)
                .gap(t.spacing.xs);
            if has_right_divider {
                sb = sb
                    .border_right_width(1.0)
                    .border_right_color(t.border.subtle);
            }
            sb
        })
        .child(Show::new(
            move || show_lines.get(),
            move || line_gutter(no_str.clone()),
        ))
        .child(sign_cell(marker, kind))
        .child(
            Node::new()
                .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                .child(content),
        )
}

fn line_gutter(num: String) -> impl View {
    Text(num).style(move || {
        let t = use_theme();
        TypedStyle::new()
            .min_width_px(28.0)
            .color(t.text.tertiary)
            .font_family(FontStack::Mono.css())
            .font_size(t.typography.caption.size)
    })
}

fn sign_cell(marker: &'static str, kind: DiffSpanKind) -> impl View {
    Text(marker).style(move || {
        let t = use_theme();
        let fg = match kind {
            DiffSpanKind::Unchanged => t.text.tertiary,
            DiffSpanKind::Inserted => t.status.success.text,
            DiffSpanKind::Deleted => t.status.danger.text,
        };
        TypedStyle::new()
            .min_width_px(12.0)
            .color(fg)
            .font_family(FontStack::Mono.css())
            .font_size(t.typography.code.size)
            .font_weight(600)
    })
}

fn row_bg(theme: &Theme, kind: DiffSpanKind) -> ColorRgba {
    match kind {
        DiffSpanKind::Unchanged => ColorRgba::TRANSPARENT,
        DiffSpanKind::Inserted => theme.status.success.subtle,
        DiffSpanKind::Deleted => theme.status.danger.subtle,
    }
}

fn render_line_content(
    plain_text: String,
    segments: Vec<InlineDiffSegment>,
    fallback_kind: DiffSpanKind,
) -> AnyView {
    if segments.is_empty() {
        return AttributedText::builder()
            .font_family(FontStack::Mono.css())
            .nv_style(TypedStyle::new().overflow_wrap(OverflowWrap::BreakWord))
            .children(
                DiffSpan::builder()
                    .text(plain_text)
                    .kind(fallback_kind)
                    .underline_inserted(false)
                    .build()
                    .into_any_view(),
            )
            .build()
            .into_any_view();
    }

    let runs = For::new(
        move || {
            segments
                .iter()
                .enumerate()
                .map(|(i, s)| (i, s.clone()))
                .collect::<Vec<(usize, InlineDiffSegment)>>()
        },
        |(i, _): &(usize, InlineDiffSegment)| *i,
        move |seg_sig| {
            let (_, seg) = seg_sig.get();
            DiffSpan::builder()
                .text(seg.text)
                .kind(seg.kind)
                .underline_inserted(seg.kind == DiffSpanKind::Inserted)
                .build()
        },
    );

    AttributedText::builder()
        .font_family(FontStack::Mono.css())
        .nv_style(TypedStyle::new().overflow_wrap(OverflowWrap::BreakWord))
        .children(runs.into_any_view())
        .build()
        .into_any_view()
}
