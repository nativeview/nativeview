//! Every field of the tables the web backend writes as CSS, with the values to try for it. A
//! test sets a value once on the node itself and once in a rule that always applies, and both
//! must come to the same. The fields come from the tables' own descriptors, so a new one takes
//! part without being listed here.

#![allow(dead_code, clippy::panic)]

#[cfg(target_arch = "wasm32")]
pub mod browser;

use core::num::NonZeroU16;

use nativeview_abi::ColorRgba;
use nativeview_abi::table::{FieldDesc, FieldKind, NO_VAL_WORD, OptEncoding, TableDesc};
use nativeview_backend_web::stylesheet::resolve_store_node_style;
use nativeview_backend_web::{WebTableRegistry, css::state::CompiledStyleRule};
use nativeview_store::{
    FlatResource, GridLine, Length, NodeId, NodeStore, NvTable, ResourceId, Rgba, RowPatch,
    RowPatchView, TempResources, TextRes, WordMask, WordOp, encode_table_header,
};
use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
use nativeview_tables::font_settings::{
    FontFeature, FontFeatures, FontTag, FontVariationAxis, FontVariations,
};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::shape::BoxShapeRes;
use nativeview_tables::tables::{
    Accessibility, BackgroundFillRes, BorderStyle, BoxBorders, BoxShadow, BoxShadows,
    CORE_TABLE_DESCS, CornerRadiusMode, CornerShapeKind, DebugId, DragDrop, GridTracks, Layout,
    MaskImage, MaskImageRes, Overlay, Responsive, Scroll, ScrollAxes, ScrollSnapAxis,
    SharedTransition, TextContent, TextOverflow, Typography, Visual, WhiteSpace,
};
use nativeview_tables::{BoxShape, CornerSpec, GridTrack};

/// The core tables whose fields are no CSS of the node, so no rule has to write them.
const NOT_STYLES: &[(&TableDesc, &str)] = &[
    (&TextContent::DESC, "the text"),
    (
        &Responsive::DESC,
        "the rules, and the names that queries and anchors look for",
    ),
    (&DragDrop::DESC, "what a drag carries"),
    (&Accessibility::DESC, "attributes"),
    (&DebugId::DESC, "attributes"),
    (
        &Overlay::DESC,
        "attributes and the place an overlay opens at, which comes from its anchor",
    ),
    (
        &SharedTransition::DESC,
        "pairs two nodes across a change of the page",
    ),
];

/// The tables whose fields a node writes as CSS: every core table that [`NOT_STYLES`] does not
/// name, so a new one takes part.
pub fn tables() -> Vec<&'static TableDesc> {
    let other = |table: &TableDesc| NOT_STYLES.iter().any(|(not, _)| not.name == table.name);
    CORE_TABLE_DESCS
        .iter()
        .copied()
        .filter(|table| !other(table))
        .collect()
}

/// Fields without a sample.
pub const NO_SAMPLE: &[(&str, &str, &str)] = &[
    (
        "nv.layout",
        "calc_exprs",
        "the expressions of the `calc()` lengths in the same patch",
    ),
    ("nv.visual", "text_highlights", "spans of the text"),
];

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
            && self
                .properties
                .iter()
                .any(|start| property.starts_with(start))
    }
}

/// The entry of [`NOT_IN_RULES`] for `property` of `field`.
pub fn not_in_rules(table: &TableDesc, field: &FieldDesc, property: &str) -> Option<usize> {
    NOT_IN_RULES
        .iter()
        .position(|entry| entry.covers(table, field, property))
}

/// `true` if [`NOT_IN_RULES`] also explains another computed value. The drawn border of corners is in
/// the declarations only: both browsers with and without `corner-shape` compute the same border.
pub fn not_computed(table: &TableDesc, field: &FieldDesc, property: &str) -> bool {
    let border = ["border", "clip-path"]
        .iter()
        .any(|start| property.starts_with(start));
    not_in_rules(table, field, property).is_some() && !(border && field.name.starts_with("corner_"))
}

/// What else the node has. Some fields only show beside others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Around {
    /// No row of the table: a rule is the first to say something about it.
    NoRow,
    /// The defaults.
    Nothing,
    Box,
    Clamp,
    ClampOneLine,
    Scroller,
    Shape,
    Concentric,
    ConcentricShape,
    Square,
    /// On a page of the server: a class of a module resets the element.
    Pressable,
}

pub const AROUND: [Around; 11] = [
    Around::NoRow,
    Around::Nothing,
    Around::Box,
    Around::Clamp,
    Around::ClampOneLine,
    Around::Scroller,
    Around::Shape,
    Around::Concentric,
    Around::ConcentricShape,
    Around::Square,
    Around::Pressable,
];

impl Around {
    /// Declarations in the base layer: `PRESSABLE_RESET_CSS` of the button.
    pub fn reset(self) -> &'static str {
        if self == Self::Pressable {
            "appearance:none;background:transparent;border:0 solid transparent;padding:0;margin:0;font:inherit;color:inherit;text-align:inherit;"
        } else {
            ""
        }
    }

    fn patch(self, res: &mut TempResources<'_>) -> RowPatch {
        let patch = RowPatch::new();
        match self {
            Self::NoRow | Self::Nothing | Self::Pressable => patch,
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
            Self::Concentric => patch
                .with(Visual::CORNER_RADIUS_MODE, CornerRadiusMode::Concentric)
                .with(Visual::BORDER_RADIUS, 12.0),
            Self::ConcentricShape => Self::Shape
                .patch(res)
                .with(Visual::CORNER_RADIUS_MODE, CornerRadiusMode::Concentric),
            Self::Square => patch
                .with(Visual::CORNER_SHAPE, CornerShapeKind::Square)
                .with(Visual::BORDER_RADIUS, 12.0),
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
    assert!(
        RowPatchView::from_words(&out).is_some(),
        "{}: not a patch: {out:?}",
        table.name
    );
    out
}

pub fn patch_words(patch: &RowPatch) -> Vec<u32> {
    let mut out = Vec::new();
    assert!(patch.write_words(&mut out));
    out
}

fn resource(field: &str, res: &mut TempResources<'_>) -> ResourceId {
    let stops = || {
        vec![
            GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
            GradientStop::new(1.0, ColorRgba::TRANSPARENT),
        ]
    };
    match field {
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
        "font_variations" => res.intern(&FontVariations::new([
            FontVariationAxis::weight(650.0).expect("an axis")
        ])),
        "font_features" => res.intern(&FontFeatures::new([
            FontFeature::new(FontTag::TNUM, 1).expect("a feature")
        ])),
        "template_columns" | "template_rows" | "auto_columns" | "auto_rows" => {
            res.intern(&GridTracks::new(vec![GridTrack::Px(40.0)]))
        }
        other => panic!("no sample for the resource field `{other}`: add one"),
    }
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
        FieldKind::Length => [Length::AUTO, Length::points(20.0), Length::percent(150.0)]
            .map(Length::to_word)
            .to_vec(),
        FieldKind::GridLine => [GridLine::Line(2), GridLine::Span(3)]
            .map(GridLine::to_word)
            .to_vec(),
        FieldKind::U32 | FieldKind::I32 | FieldKind::Enum if bits >= 8 => vec![1, 7],
        FieldKind::U32 | FieldKind::I32 | FieldKind::Enum => (0..1 << bits).collect(),
        FieldKind::Resource => unreachable!("see `resource`"),
        FieldKind::Str | FieldKind::Node | FieldKind::U64 | FieldKind::I64 | FieldKind::F64 => {
            panic!(
                "no sample for `{}` of the kind {:?}: add one, or name it in `NO_SAMPLE`",
                field.name, field.kind
            )
        }
    }
}

/// The values to try for `field`, none if [`NO_SAMPLE`] says why.
pub fn samples(table: &TableDesc, field: &FieldDesc, res: &mut TempResources<'_>) -> Vec<Sample> {
    if NO_SAMPLE
        .iter()
        .any(|&(of, name, _)| (of, name) == (table.name, field.name))
    {
        return Vec::new();
    }
    let inherited = table.inherited;
    let index = table
        .fields
        .iter()
        .position(|f| f.name == field.name)
        .expect("a field of the table");
    let explicit =
        inherited.then(|| WordOp::scalar(0, WordMask(1 << index), 1 << index).expect("op"));
    let with_explicit = |ops: &[WordOp]| {
        let all: Vec<WordOp> = explicit.into_iter().chain(ops.iter().copied()).collect();
        words(table, &all)
    };
    let name = |value: &dyn core::fmt::Display| format!("{}.{} = {value}", table.name, field.name);
    if field.kind == FieldKind::Resource {
        let id = resource(field.name, res);
        let op = |id| with_explicit(&[WordOp::resource(field.word, id).expect("op")]);
        return vec![Sample {
            name: name(&"a resource"),
            set: op(id),
            clear: op(ResourceId::NONE),
            inherited,
        }];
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
            .map(|v| Sample {
                name: name(&format_args!("Some({v:#x})")),
                set: wide(1, v),
                clear: wide(0, 0),
                inherited,
            })
            .collect();
    }
    let mask = if field.bits >= 32 {
        u32::MAX
    } else {
        ((1 << field.bits) - 1) << field.shift
    };
    let op =
        |bits: u32| with_explicit(&[WordOp::scalar(field.word, WordMask(mask), bits).expect("op")]);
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
    pub const ALL: [Self; 5] = [
        Self::Own,
        Self::SetByRule,
        Self::Unset,
        Self::ClearedByRule,
        Self::OwnDefault,
    ];
}

fn view(words: &[u32]) -> RowPatchView<'_> {
    RowPatchView::from_words(words).expect("a patch")
}

impl Around {
    /// Gives `id` what is around the `samples`.
    fn apply(self, samples: &[&Sample], id: NodeId, res: &mut TempResources<'_>) {
        let around = patch_words(&self.patch(res));
        if self != Self::NoRow {
            for sample in samples.iter().filter(|sample| !sample.inherited) {
                res.tx().apply_row_patch(id, view(&sample.clear));
            }
        }
        res.tx().apply_row_patch(id, view(&around));
    }
}

/// A rule per patch, which all apply, the later ones above the earlier ones.
fn set_rules(patches: &[&[u32]], id: NodeId, res: &mut TempResources<'_>) {
    let rules = patches.iter().zip(1..).map(|(words, width)| {
        StyleRule::media(
            MediaQuery::min_width(width),
            RowPatch::from_view(view(words)),
        )
    });
    res.tx()
        .edit::<Responsive>(id)
        .style_rules(Some(&StyleRules::new(rules.collect::<Vec<_>>())));
}

/// Two samples on a node: in two rules, or as its own. A rule can also take a value of the node back.
pub fn style_pair(
    by_rules: bool,
    around: Around,
    pair: [(&Sample, Takes); 2],
    id: NodeId,
    res: &mut TempResources<'_>,
) {
    around.apply(&pair.map(|(sample, _)| sample), id, res);
    let said = pair.map(|(sample, takes)| match takes {
        Takes::Set => sample.set.as_slice(),
        Takes::Back => sample.clear.as_slice(),
    });
    if by_rules {
        for (sample, _) in pair.iter().filter(|(_, takes)| *takes == Takes::Back) {
            res.tx().apply_row_patch(id, view(&sample.set));
        }
        set_rules(&said, id, res);
    } else {
        for words in said {
            res.tx().apply_row_patch(id, view(words));
        }
    }
}

/// What a rule does with a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// The rule sets it.
    Set,
    /// The node has it, and the rule takes it back.
    Back,
}

pub fn style(way: Way, around: Around, sample: &Sample, id: NodeId, res: &mut TempResources<'_>) {
    around.apply(&[sample], id, res);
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
    set_rules(&[rule.as_slice()], id, res);
}

/// What a rule leaves out on some nodes only.
pub fn not_on_this_node(
    around: Around,
    table: &TableDesc,
    field: &FieldDesc,
    property: &str,
) -> bool {
    // A radius for all corners in a rule wins over the radius per corner of the node, which wins on
    // the node itself.
    let corners = around == Around::Shape
        && (table.name, field.name) == ("nv.visual", "border_radius")
        && property.starts_with("border-");
    // A `Scroll` row hides the overflow by being there, and has axes. No rule makes a node a scroll
    // container.
    let scroller = around == Around::NoRow
        && table.name == Scroll::DESC.name
        && (["fading_edge_length", "paging"].contains(&field.name)
            || [
                "overflow",
                "overflow-x",
                "overflow-y",
                "overflow-block",
                "overflow-inline",
            ]
            .contains(&property));
    // A square node with a shape says so with the radius alone.
    let square =
        around == Around::Square && field.name == "border_shape" && property.starts_with("corner-");
    // A shape with other than round corners is drawn as a path, which does not know concentric ones.
    let path = around == Around::ConcentricShape
        && field.name == "corner_shape"
        && property.starts_with("border-");
    corners || scroller || square || path
}

/// The declarations of a node and of its rules.
pub fn css_of(store: &NodeStore, id: NodeId) -> (String, Vec<CompiledStyleRule>) {
    let style = resolve_store_node_style(store, id, &WebTableRegistry::default(), true, |_| false);
    (
        style
            .structural_rule
            .map_or(String::new(), |(_, decls)| decls),
        style.style_rules,
    )
}

/// The declarations in a rule.
pub fn body(rule: &str) -> &str {
    rule[rule.rfind('{').expect("a rule") + 1..].trim_end_matches('}')
}

/// The names in `a:1;b:"x;y";`, each with its value. A line (`border:1px solid red`) counts as its
/// width, style and color.
pub fn declarations(css: &str) -> Vec<(&str, &str)> {
    let (mut quoted, mut depth, mut start) = (false, 0, 0);
    let mut out = Vec::new();
    for (at, c) in css.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth -= 1,
            ';' if !quoted && depth == 0 => {
                let (name, value) = css[start..at].split_once(':').expect("a declaration");
                let parts: Vec<&str> = value.splitn(3, ' ').collect();
                match (name, parts.as_slice()) {
                    ("border", &[width, style, color]) => out.extend([
                        ("border-width", width),
                        ("border-style", style),
                        ("border-color", color),
                    ]),
                    ("outline", &[width, style, color]) => out.extend([
                        ("outline-width", width),
                        ("outline-style", style),
                        ("outline-color", color),
                    ]),
                    _ => out.push((name, value)),
                }
                start = at + 1;
            }
            _ => {}
        }
    }
    assert_eq!(start, css.len(), "an unfinished declaration: {css}");
    out
}

/// `true` if one of the two names stands for the other (`padding` and `padding-top`). One side or
/// corner of a border counts as the border: a browser test compares those.
pub fn same_property(a: &str, b: &str) -> bool {
    for part in ["-width", "-style", "-color", "-radius"] {
        let border = |name: &str| name.starts_with("border-") && name.ends_with(part);
        if border(a) && border(b) {
            return true;
        }
    }
    let within = |long: &str, short: &str| {
        long.strip_prefix(short)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    };
    within(a, b) || within(b, a)
}

/// Declarations of `of` that `than` does not have, or has with another value.
pub fn changed<'a>(of: &'a str, than: &str) -> Vec<(&'a str, &'a str)> {
    let than = declarations(than);
    declarations(of)
        .into_iter()
        .filter(|decl| !than.contains(decl))
        // The ring around a hit area reads a side that nobody wrote as zero.
        .filter(|&(name, value)| !(name.starts_with("--nv-ho") && value == "0px"))
        // What a border has in the base layer.
        .filter(|&decl| {
            decl != ("border-color", "transparent") && decl != ("border-style", "solid")
        })
        .collect()
}

/// Turns on the parts of the backend that wait for a builder call (these patches are raw words).
pub fn mark_all_used() {
    nativeview_store::WIRE_DECODER_WITNESS.mark();
    nativeview_store::CONST_PATCH_WITNESS.mark();
}
