//! Every field of the tables the web backend writes as CSS, with the values to try for it. A
//! test sets a value once on the node itself and once in a rule that always applies, and both
//! must come to the same. The fields come from the tables' own descriptors, so a new one takes
//! part without being listed here.

#![allow(dead_code, clippy::panic)]

use core::num::NonZeroU16;

use nativeview_abi::table::{FieldDesc, FieldKind, OptEncoding, TableDesc, NO_VAL_WORD};
use nativeview_abi::ColorRgba;
use nativeview_store::{
    encode_table_header, FlatResource, GridLine, Length, NodeId, NvTable, ResourceId, Rgba,
    RowPatch, RowPatchView, TempResources, TextRes, WordMask, WordOp,
};
use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
use nativeview_tables::font_settings::{FontFeature, FontFeatures, FontTag, FontVariationAxis, FontVariations};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::shape::BoxShapeRes;
use nativeview_tables::tables::{
    BackgroundFillRes, BorderStyle, BoxBorders, BoxShadow, BoxShadows, GridItem, GridLayout,
    GridTracks, Interaction, Layout, MaskImage, MaskImageRes, Responsive, Scroll,
    ScrollAxes, ScrollSnapAxis, TextOverflow, Transform, Typography, Visual, WhiteSpace,
};
use nativeview_tables::{BoxShape, CornerSpec, GridTrack};

/// The tables of the base writer (`write_store_node_css`).
pub fn tables() -> [&'static TableDesc; 8] {
    [
        &Layout::DESC,
        &GridLayout::DESC,
        &GridItem::DESC,
        &Visual::DESC,
        &Typography::DESC,
        &Scroll::DESC,
        &Interaction::DESC,
        &Transform::DESC,
    ]
}

/// What a rule deliberately does not write.
#[derive(Debug)]
pub struct NotInRules {
    pub fields: &'static [(&'static str, &'static str)],
    /// Starts of the property names, `""` for all.
    pub properties: &'static [&'static str],
    pub why: &'static str,
}

pub const NOT_IN_RULES: &[NotInRules] = &[
    NotInRules {
        fields: &[("nv.scroll", "axes")],
        properties: &[""],
        why: "makes a node a scroll container, whose classes, listeners and offsets come from the \
              node itself. Rules change overflow_x and overflow_y",
    },
    NotInRules {
        fields: &[("nv.visual", "corner_curve"), ("nv.visual", "corner_shape")],
        properties: &["--nv-bs-", "clip-path", "position", "border"],
        why: "the drawn border for browsers without `corner-shape` is set up once per node. Rules \
              change `corner-shape` itself",
    },
    NotInRules {
        fields: &[
            ("nv.visual", "border_radius"),
            ("nv.visual", "border_width"),
            ("nv.visual", "border_style"),
            ("nv.visual", "border_shape"),
            ("nv.visual", "corner_radius_mode"),
            ("nv.visual", "corner_shape"),
        ],
        properties: &["--nv-cr-"],
        why: "the estimate for concentric corners inside, until the script measures the real ones",
    },
    NotInRules {
        fields: &[("nv.visual", "outline_width")],
        properties: &["outline-color"],
        why: "an outline without any color has the one of the text in a rule. `transparent` there \
              would hide a color that another rule sets",
    },
];

impl NotInRules {
    pub fn covers(&self, table: &TableDesc, field: &FieldDesc, property: &str) -> bool {
        self.fields.contains(&(table.name, field.name))
            && self.properties.iter().any(|start| property.starts_with(start))
    }
}

/// The entry of [`NOT_IN_RULES`] for `property` of `field`.
pub fn not_in_rules(table: &TableDesc, field: &FieldDesc, property: &str) -> Option<usize> {
    NOT_IN_RULES.iter().position(|entry| entry.covers(table, field, property))
}

/// What else the node has. Some fields only show beside others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Around {
    Nothing,
    Box,
    Clamp,
    ClampOneLine,
    Scroller,
    Shape,
}

pub const AROUND: [Around; 6] =
    [Around::Nothing, Around::Box, Around::Clamp, Around::ClampOneLine, Around::Scroller, Around::Shape];

impl Around {
    fn patch(self, res: &mut TempResources<'_>) -> RowPatch {
        let patch = RowPatch::new();
        match self {
            Self::Nothing => patch,
            Self::Box => patch
                .with(Visual::BORDER_WIDTH, 2.0)
                .with(Visual::BORDER_COLOR, Rgba::rgb(9, 8, 7))
                .with(Visual::BORDER_RADIUS, 12.0)
                .with(Visual::OUTLINE_WIDTH, 2.0)
                .with(Visual::OUTLINE_COLOR, Rgba::rgb(1, 2, 3))
                .with(Visual::BACKGROUND, Rgba::rgb(200, 210, 220))
                .with(Layout::MAX_HEIGHT, Length::points(300.0)),
            Self::Clamp => patch
                .with(Typography::MAX_LINES, NonZeroU16::new(2))
                .with(Typography::TEXT_OVERFLOW, TextOverflow::Clip),
            Self::ClampOneLine => patch
                .with(Typography::MAX_LINES, NonZeroU16::new(1))
                .with(Typography::WHITE_SPACE, WhiteSpace::NoWrap),
            Self::Scroller => patch
                .with(Scroll::AXES, ScrollAxes::Both)
                .with(Scroll::SCROLL_SNAP_AXIS, ScrollSnapAxis::Y),
            Self::Shape => {
                let id = res.intern(&BoxShapeRes(BoxShape::corners(
                    CornerSpec::round(4.0),
                    CornerSpec::round(8.0),
                    CornerSpec::round(12.0),
                    CornerSpec::round(16.0),
                )));
                patch.with_res_id(Visual::BORDER_SHAPE, id)
            }
        }
    }
}

/// One value of one field, as patch words.
pub struct Sample {
    pub name: String,
    pub set: Vec<u32>,
    /// The same field back at its default.
    pub clear: Vec<u32>,
    inherited: bool,
}

fn words(table: &TableDesc, ops: &[WordOp]) -> Vec<u32> {
    let mut out = vec![1];
    out.extend(encode_table_header(table.key, ops.len() as u32));
    for op in ops {
        out.extend(op.encode_words());
    }
    assert!(RowPatchView::from_words(&out).is_some(), "{}: not a patch: {out:?}", table.name);
    out
}

fn patch_words(patch: &RowPatch) -> Vec<u32> {
    let mut out = Vec::new();
    assert!(patch.write_words(&mut out));
    out
}

fn resource(field: &str, res: &mut TempResources<'_>) -> Option<ResourceId> {
    let stops = || {
        vec![
            GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
            GradientStop::new(1.0, ColorRgba::TRANSPARENT),
        ]
    };
    Some(match field {
        "box_borders" => {
            let mut sides = BoxBorders::EMPTY;
            sides.set_side_width(0, 3.0);
            sides.set_side_style(0, BorderStyle::Dashed);
            res.intern(&sides)
        }
        "box_shadows" => res.intern(&BoxShadows::new([BoxShadow {
            offset_x: 1.0,
            offset_y: 2.0,
            blur_radius: 3.0,
            spread_radius: 0.0,
            color: Rgba::BLACK,
            inset: false,
        }])),
        "background_fill" => res.intern(&BackgroundFillRes(BackgroundFill::linear(45.0, stops()))),
        "clip_path" | "border_shape" => res.intern(&BoxShapeRes(BoxShape::rect(7.0))),
        "filter" | "backdrop_filter" => {
            res.intern(&FilterListRes(FilterList::from([Filter::Blur(8.0)])))
        }
        "mask_image" => res.intern(&MaskImageRes(MaskImage::linear(180.0, stops()))),
        "font_family" => res.intern(&TextRes::from("Courier")),
        "list_marker" | "text_overflow_token" => res.intern(&TextRes::from("more")),
        "font_variations" => {
            res.intern(&FontVariations::new([FontVariationAxis::weight(650.0).expect("an axis")]))
        }
        "font_features" => {
            res.intern(&FontFeatures::new([FontFeature::new(FontTag::TNUM, 1).expect("a feature")]))
        }
        "template_columns" | "template_rows" | "auto_columns" | "auto_rows" => {
            res.intern(&GridTracks::new(vec![GridTrack::Px(40.0)]))
        }
        // Expressions of the `calc()` lengths in the same patch, and highlights that are spans of
        // the text: neither is a declaration of its own.
        "calc_exprs" | "text_highlights" => return None,
        other => panic!("no sample for the resource field `{other}`: add one"),
    })
}

/// Payload bits of the values to try for a field without `Option` around it.
fn payloads(field: &FieldDesc, bits: u8) -> Vec<u32> {
    if let Some(set) = field.values {
        let mut all: Vec<u32> = set.values.iter().map(|&(_, value)| value).collect();
        if set.flags {
            all.push(0);
        }
        return all;
    }
    match field.kind {
        FieldKind::F32 => vec![3.0f32.to_bits(), 0.25f32.to_bits(), 24.0f32.to_bits()],
        FieldKind::Bool => vec![0, 1],
        FieldKind::Color => vec![Rgba::rgb(17, 34, 51).to_word()],
        FieldKind::Length => {
            [Length::AUTO, Length::points(20.0), Length::percent(150.0)].map(Length::to_word).to_vec()
        }
        FieldKind::GridLine => [GridLine::Line(2), GridLine::Span(3)].map(GridLine::to_word).to_vec(),
        FieldKind::U32 | FieldKind::I32 | FieldKind::Enum if bits >= 8 => vec![1, 7],
        FieldKind::U32 | FieldKind::I32 | FieldKind::Enum => (0..1 << bits).collect(),
        FieldKind::Str | FieldKind::Resource | FieldKind::Node => Vec::new(),
        FieldKind::U64 | FieldKind::I64 | FieldKind::F64 => Vec::new(),
    }
}

/// The values to try for `field`. Strings cannot stand in a patch and have none.
pub fn samples(table: &TableDesc, field: &FieldDesc, res: &mut TempResources<'_>) -> Vec<Sample> {
    let inherited = table.inherited;
    let index = table.fields.iter().position(|f| f.name == field.name).expect("a field of the table");
    let explicit = inherited.then(|| WordOp::scalar(0, WordMask(1 << index), 1 << index).expect("op"));
    let with_explicit = |ops: &[WordOp]| {
        let all: Vec<WordOp> = explicit.into_iter().chain(ops.iter().copied()).collect();
        words(table, &all)
    };
    let name = |value: &dyn core::fmt::Display| format!("{}.{} = {value}", table.name, field.name);
    if field.kind == FieldKind::Resource {
        let Some(id) = resource(field.name, res) else { return Vec::new() };
        let op = |id| with_explicit(&[WordOp::resource(field.word, id).expect("op")]);
        return vec![Sample { name: name(&"a resource"), set: op(id), clear: op(ResourceId::NONE), inherited }];
    }
    if matches!(field.kind, FieldKind::Str) {
        return Vec::new();
    }
    if field.val_word != NO_VAL_WORD {
        let bit = WordMask(1 << field.shift);
        let wide = |present: u32, value: u32| {
            with_explicit(&[
                WordOp::scalar(field.word, bit, present << field.shift).expect("op"),
                WordOp::scalar(field.val_word, WordMask::ALL, value).expect("op"),
            ])
        };
        return payloads(field, 32)
            .into_iter()
            .map(|v| Sample { name: name(&format_args!("Some({v:#x})")), set: wide(1, v), clear: wide(0, 0), inherited })
            .collect();
    }
    let mask = if field.bits >= 32 { u32::MAX } else { ((1 << field.bits) - 1) << field.shift };
    let op = |bits: u32| with_explicit(&[WordOp::scalar(field.word, WordMask(mask), bits).expect("op")]);
    let default = table.defaults[usize::from(field.word)] & mask;
    payloads(field, field.bits)
        .into_iter()
        .map(|v| match field.opt_encoding {
            OptEncoding::Bit0Present => v << 1 | 1,
            OptEncoding::PlusOne => v + 1,
            _ => v,
        })
        .map(|v| Sample {
            name: name(&format_args!("{v:#x}")),
            set: op((v << field.shift) & mask),
            clear: op(default),
            inherited,
        })
        .collect()
}

/// How a node comes to a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// The node has the value itself.
    Own,
    /// The node does not have it, a rule sets it.
    SetByRule,
    /// Neither sets it.
    Unset,
    /// The node has it, a rule takes it back.
    ClearedByRule,
    /// The node has the default, and says so.
    OwnDefault,
}

impl Way {
    pub const ALL: [Self; 5] =
        [Self::Own, Self::SetByRule, Self::Unset, Self::ClearedByRule, Self::OwnDefault];
}

pub fn style(way: Way, around: Around, sample: &Sample, id: NodeId, res: &mut TempResources<'_>) {
    let around = patch_words(&around.patch(res));
    let view = |words| RowPatchView::from_words(words).expect("a patch");
    res.tx().apply_row_patch(id, view(&around));
    if !sample.inherited {
        // A `Scroll` row writes declarations by being there: every node has the row.
        res.tx().apply_row_patch(id, view(&sample.clear));
    }
    res.tx().apply_row_patch(id, view(&around));
    let own = matches!(way, Way::Own | Way::ClearedByRule);
    if own {
        res.tx().apply_row_patch(id, view(&sample.set));
    }
    if way == Way::OwnDefault {
        res.tx().apply_row_patch(id, view(&sample.clear));
    }
    let rule = match way {
        Way::SetByRule => &sample.set,
        Way::ClearedByRule => &sample.clear,
        Way::Own | Way::Unset | Way::OwnDefault => return,
    };
    let rules = StyleRules::new(vec![StyleRule::media(
        MediaQuery::min_width(1),
        RowPatch::from_view(view(rule)),
    )]);
    res.tx().edit::<Responsive>(id).style_rules(Some(&rules));
}

/// Turns on the parts of the backend that wait for a builder call (these patches are raw words).
pub fn mark_all_used() {
    nativeview_store::WIRE_DECODER_WITNESS.mark();
    nativeview_store::CONST_PATCH_WITNESS.mark();
}
