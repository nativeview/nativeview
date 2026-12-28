//! What an app can show of changed source without a build.
//!
//! Classes, calls on a style, texts, element values, and live structural `view!` template edits
//! (`Code::Template`) are compared against the source the app was built from. Any other difference
//! needs a build.

pub(crate) mod outer;
pub(crate) mod slots;

use std::collections::BTreeSet;
use std::fmt;

use nativeview_style_live::{Code, Expr, Part, class_program, value_program};
use nativeview_view_syntax::{
    ByteSpan, InterpPart, LexTables, StringAnalysis, SyntaxError, analyze_unescaped_template,
    unescape_rust_string,
};

use crate::change::Patch;
use crate::source::{Source, first_line};
use crate::structure::ElementMap;
use crate::structure::template::DiffContext;

use outer::{
    OuterItem, added_only_use_stmt, collect_parsed_views, diff_use_stmt, outer_items,
    outermost_view_indices, same_lex_slice, verify_added_use_idents,
};
use slots::{RangeItems, calls, slots as collect_slots};
pub(crate) use slots::{Slot, class_strings};

/// Something else stands at a place of the build now.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveEdit {
    /// Line in the source of the build, from 1.
    pub line: u32,
    /// Column in that line, from 1, in characters as the compiler counts them.
    pub column: u32,
    /// The new code.
    pub code: Code,
}

/// Why a change cannot be shown without a build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedsBuild(String);

impl NeedsBuild {
    #[inline]
    pub(crate) fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

impl fmt::Display for NeedsBuild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NeedsBuild {}

/// Distinguishes a slot value-compilation failure (same token structure, bad/empty/dynamic value)
/// from a token-structure mismatch (which triggers structural `LiveTemplate` diffing).
pub(crate) enum TokenDiffErr {
    SlotValue(NeedsBuild),
    TokenMismatch(NeedsBuild),
}

/// What an input of an element takes. The app writes the new value without the compiler, so it has
/// to be one that the compiler accepts too.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Takes {
    /// `f32`.
    Number,
    /// `bool`.
    Switch,
    /// `i32`, or `None`.
    Index,
    /// A string, or `None`.
    Text,
    /// A value of this type.
    Type(&'static str),
    /// A value of this type, or `None`.
    Option(&'static str),
}

/// The inputs of `Node`, `LeafNode` and `Text` whose value the app can write again. All others are
/// handlers, or set up something once.
pub(crate) const VALUES: &[(&str, Takes)] = &[
    ("anchor_fill", Takes::Type("AnchorSizeMatch")),
    ("anchor_flip", Takes::Switch),
    ("anchor_name", Takes::Text),
    ("anchor_offset", Takes::Number),
    ("anchor_placement", Takes::Type("AnchorPlacement")),
    ("anchor_scope", Takes::Switch),
    ("anchor_shift", Takes::Switch),
    ("anchor_target", Takes::Text),
    ("aria_keyshortcuts", Takes::Text),
    ("bg", Takes::Type("ColorRgba")),
    ("border_color", Takes::Type("ColorRgba")),
    ("border_radius", Takes::Number),
    ("border_width", Takes::Number),
    ("color", Takes::Type("ColorRgba")),
    ("debug_id", Takes::Text),
    ("display", Takes::Type("Display")),
    ("font_size", Takes::Number),
    ("height", Takes::Type("Length")),
    ("inert", Takes::Switch),
    ("is_group", Takes::Switch),
    ("opacity", Takes::Number),
    ("outline_color", Takes::Type("ColorRgba")),
    ("outline_offset", Takes::Number),
    ("outline_width", Takes::Number),
    ("show_on", Takes::Option("MediaQuery")),
    ("slot", Takes::Text),
    ("test_id", Takes::Text),
    ("transform", Takes::Type("Transform2D")),
    ("until_found", Takes::Switch),
    ("width", Takes::Type("Length")),
    ("z_index", Takes::Index),
];

impl Takes {
    pub(crate) fn accepts(self, value: &Expr) -> bool {
        match (self, value) {
            (Self::Number, Expr::Float(_))
            | (Self::Switch, Expr::Bool(_))
            | (Self::Text, Expr::Str(_)) => true,
            (Self::Index, Expr::Int(v)) => i32::try_from(*v).is_ok(),
            (Self::Index | Self::Text | Self::Option(_), Expr::Const(name))
                if name == "Option::None" =>
            {
                true
            }
            (Self::Index, Expr::Call(name, args)) if name == "Option::Some" => {
                matches!(args.as_slice(), [value @ Expr::Int(_)] if self.accepts(value))
            }
            (Self::Option(of), Expr::Call(name, args)) if name == "Option::Some" => {
                matches!(args.as_slice(), [value] if Self::Type(of).accepts(value))
            }
            (Self::Type(of) | Self::Option(of), value) => type_of(value) == Some(of),
            _ => false,
        }
    }
}

fn type_of(value: &Expr) -> Option<&str> {
    match value {
        Expr::Const(path) | Expr::Call(path, _) => path.split_once("::").map(|(of, _)| of),
        Expr::Chain(first, _) => type_of(first),
        _ => None,
    }
}

/// Everything that differs between the source an app was `built` from and that of `now`.
///
/// - A class string: `class: ".."`, `tw!("..")`, a string of `recipe!`.
/// - A call behind `TypedStyle::new()`, `TypedStyle::row()` and the like.
/// - A text of `view!`. The expressions in it have to be those of the build, in any order.
/// - A value of an element, such as `Node(opacity: 0.5)`.
/// - Structural `view!` template edits (`Code::Template`): swapping, moving, wrapping, unwrapping,
///   inserting, or removing static nodes, compiled slots, and literal-prop components within a
///   `ViewBlock` (plus benign `use` imports referenced solely by emitted `NewComponent`s).
///
/// ```rust
/// use nativeview_edit::live_edits;
///
/// let built = r#"view! { Text("Plans", class: "p-4") }"#;
/// let edits = live_edits(built, r#"view! { Text("Prices", class: "p-6") } // moved"#)?;
/// assert_eq!(edits.iter().map(|e| (e.line, e.column)).collect::<Vec<_>>(), [(1, 9), (1, 30)]);
/// assert!(live_edits(built, r#"view! { Title("Plans", class: "p-4") }"#).is_err());
/// # Ok::<(), nativeview_edit::NeedsBuild>(())
/// ```
///
/// # Errors
/// When anything else is different, or when something new is calculated, duplicates a slot,
/// crosses a `ViewBlock`/component scope boundary, or is not valid.
pub fn live_edits(built: &str, now: &str) -> Result<Vec<LiveEdit>, NeedsBuild> {
    if built == now {
        return Ok(Vec::new());
    }
    live_edits_core(built, now, None)
}

/// Like [`live_edits`], using tracked pre-built and current [`ElementMap`]s (e.g. carrying
/// Studio's explicit [`MovedRange`](crate::MovedRange) identities across duplicate siblings).
pub fn live_edits_with_elements(
    built: &str,
    now: &str,
    built_elements: &ElementMap,
    now_elements: &ElementMap,
) -> Result<Vec<LiveEdit>, NeedsBuild> {
    if built == now
        && same_element_id_order(
            built_elements,
            now_elements,
            ByteSpan::new(0, built.len()),
            ByteSpan::new(0, now.len()),
        )
    {
        return Ok(Vec::new());
    }
    live_edits_core(built, now, Some((built_elements, now_elements)))
}

/// Returns `true` when `built_map` and `now_map` have the exact same pre-order `ElementId`
/// sequence inside `(built_span, now_span)` (guaranteeing no nodes were reordered, added, or
/// removed, including Studio `MovedRange` swaps of byte-identical siblings).
pub(crate) fn same_element_id_order(
    built_map: &ElementMap,
    now_map: &ElementMap,
    built_span: ByteSpan,
    now_span: ByteSpan,
) -> bool {
    let b_ids = built_map
        .iter()
        .filter(|&(_, sp)| sp.start >= built_span.start && sp.end <= built_span.end)
        .map(|(id, _)| id);
    let n_ids = now_map
        .iter()
        .filter(|&(_, sp)| sp.start >= now_span.start && sp.end <= now_span.end)
        .map(|(id, _)| id);
    b_ids.eq(n_ids)
}

fn live_edits_core(
    built_src: &str,
    now_src: &str,
    tracked_maps: Option<(&ElementMap, &ElementMap)>,
) -> Result<Vec<LiveEdit>, NeedsBuild> {
    let tokenize =
        |text| LexTables::tokenize(text).map_err(|e| NeedsBuild(SyntaxError::from(e).to_string()));
    let (built_tables, now_tables) = (tokenize(built_src)?, tokenize(now_src)?);
    let built = Source::new(built_tables.lex(built_src));
    let now = Source::new(now_tables.lex(now_src));
    let (before, after) = (collect_slots(&built), collect_slots(&now));

    let owned_maps: (ElementMap, ElementMap);
    let (built_map, now_map) = match tracked_maps {
        Some((bm, nm)) => (bm, nm),
        None => {
            let bm = ElementMap::new(built_src);
            let nm = bm.update(now_src, &Patch::between(built_src, now_src), &[]);
            owned_maps = (bm, nm);
            (&owned_maps.0, &owned_maps.1)
        }
    };

    // Fast path ONLY when ElementIds are in identical order (never run linear token diff across
    // reordered nodes — Opus F7!).
    if same_element_id_order(
        built_map,
        now_map,
        ByteSpan::new(0, built_src.len()),
        ByteSpan::new(0, now_src.len()),
    ) {
        let mut fast_edits = Vec::new();
        match diff_token_range(
            &built,
            ByteSpan::new(0, built_src.len()),
            &now,
            ByteSpan::new(0, now_src.len()),
            &before,
            &after,
            &mut fast_edits,
        ) {
            Ok(()) => return Ok(fast_edits),
            Err(TokenDiffErr::SlotValue(err)) => return Err(err),
            Err(TokenDiffErr::TokenMismatch(_)) => {}
        }
    }

    let built_views = collect_parsed_views(&built.lex);
    let now_views = collect_parsed_views(&now.lex);
    let built_outer_views = outermost_view_indices(&built_views);
    let now_outer_views = outermost_view_indices(&now_views);

    let mut ctx = DiffContext {
        built: &built,
        now: &now,
        built_slots: &before,
        now_slots: &after,
        built_map,
        now_map,
        built_views: &built_views,
        now_views: &now_views,
        edits: Vec::new(),
        new_component_names: BTreeSet::new(),
        new_component_tag_spans: Vec::new(),
    };

    let was_stream = outer_items(&built, &before, &built_views, &built_outer_views);
    let is_stream = outer_items(&now, &after, &now_views, &now_outer_views);
    let mut added_use_idents: BTreeSet<String> = BTreeSet::new();
    let mut added_use_leaf_spans: Vec<ByteSpan> = Vec::new();

    let (mut wi, mut ii) = (0usize, 0usize);
    while wi < was_stream.len() || ii < is_stream.len() {
        match (was_stream.get(wi), is_stream.get(ii)) {
            (Some(OuterItem::Token(a)), Some(OuterItem::Token(b))) if a == b => {
                wi += 1;
                ii += 1;
            }
            (Some(OuterItem::Slot(a)), Some(OuterItem::Slot(b)))
                if before[*a].is_like(&after[*b]) =>
            {
                edit(&built, &before[*a], &now, &after[*b], &mut ctx.edits)?;
                wi += 1;
                ii += 1;
            }
            (Some(OuterItem::ViewBody(bi)), Some(OuterItem::ViewBody(ni))) => {
                let b_block = built_views[*bi].1.clone();
                let n_block = now_views[*ni].1.clone();
                ctx.diff_view_block(&b_block, &n_block, true)?;
                wi += 1;
                ii += 1;
            }
            (
                Some(OuterItem::UseStmt {
                    start_tok: bs,
                    semi_tok: be,
                    ..
                }),
                Some(OuterItem::UseStmt {
                    start_tok: ns,
                    semi_tok: ne,
                    span: nspan,
                }),
            ) => {
                if same_lex_slice(&built.lex, *bs, *be + 1, &now.lex, *ns, *ne + 1) {
                    wi += 1;
                    ii += 1;
                } else if let Some(added) = diff_use_stmt(&built.lex, *bs, *be, &now.lex, *ns, *ne)
                {
                    for (ident, sp) in added {
                        if !added_use_idents.insert(ident.clone()) {
                            return Err(NeedsBuild::new(format!(
                                "`{ident}` is imported more than once"
                            )));
                        }
                        added_use_leaf_spans.push(sp);
                    }
                    wi += 1;
                    ii += 1;
                } else if let Some(added) = added_only_use_stmt(&now.lex, *ns, *ne) {
                    for (ident, sp) in added {
                        if !added_use_idents.insert(ident.clone()) {
                            return Err(NeedsBuild::new(format!(
                                "`{ident}` is imported more than once"
                            )));
                        }
                        added_use_leaf_spans.push(sp);
                    }
                    ii += 1;
                } else {
                    return Err(NeedsBuild(format!(
                        "`{}` is new here",
                        first_line(nspan.slice(now_src))
                    )));
                }
            }
            (
                _,
                Some(OuterItem::UseStmt {
                    start_tok: ns,
                    semi_tok: ne,
                    span: nspan,
                }),
            ) => {
                if let Some(added) = added_only_use_stmt(&now.lex, *ns, *ne) {
                    for (ident, sp) in added {
                        if !added_use_idents.insert(ident.clone()) {
                            return Err(NeedsBuild::new(format!(
                                "`{ident}` is imported more than once"
                            )));
                        }
                        added_use_leaf_spans.push(sp);
                    }
                    ii += 1;
                } else {
                    return Err(NeedsBuild(format!(
                        "`{}` is new here",
                        first_line(nspan.slice(now_src))
                    )));
                }
            }
            (_, Some(item)) => {
                return Err(NeedsBuild(format!(
                    "`{}` is new here",
                    item.code(&now, &after, &now_views)
                )));
            }
            (Some(item), None) => {
                return Err(NeedsBuild(format!(
                    "`{}` is gone",
                    item.code(&built, &before, &built_views)
                )));
            }
            (None, None) => break,
        }
    }

    verify_added_use_idents(
        &now.lex,
        &added_use_idents,
        &added_use_leaf_spans,
        &ctx.new_component_names,
        &ctx.new_component_tag_spans,
    )?;

    Ok(ctx.edits)
}

/// Compares `built_range` and `now_range` token-by-token modulo `Slot::{Class, Calls, Text, Value}`,
/// pushing value edits keyed at `built`'s coordinates into `edits`.
pub(crate) fn diff_token_range(
    built: &Source<'_>,
    built_range: ByteSpan,
    now: &Source<'_>,
    now_range: ByteSpan,
    built_slots: &[Slot],
    now_slots: &[Slot],
    edits: &mut Vec<LiveEdit>,
) -> Result<(), TokenDiffErr> {
    let mut was = RangeItems::new(built, built_slots, built_range);
    let mut is = RangeItems::new(now, now_slots, now_range);
    let mut first_slot_err: Option<NeedsBuild> = None;
    loop {
        match (was.next(), is.next()) {
            (None, None) => {
                return match first_slot_err {
                    Some(err) => Err(TokenDiffErr::SlotValue(err)),
                    None => Ok(()),
                };
            }
            (Some(slots::Item::Token(a)), Some(slots::Item::Token(b))) if a == b => {}
            (Some(slots::Item::Slot(a)), Some(slots::Item::Slot(b))) if a.is_like(b) => {
                if first_slot_err.is_none()
                    && let Err(err) = edit(built, a, now, b, edits)
                {
                    first_slot_err = Some(err);
                }
            }
            (_, Some(item)) => {
                return Err(TokenDiffErr::TokenMismatch(NeedsBuild(format!(
                    "`{}` is new here",
                    item.code(now)
                ))));
            }
            (Some(item), None) => {
                return Err(TokenDiffErr::TokenMismatch(NeedsBuild(format!(
                    "`{}` is gone",
                    item.code(built)
                ))));
            }
        }
    }
}

fn edit(
    built: &Source<'_>,
    was: &Slot,
    now: &Source<'_>,
    is: &Slot,
    edits: &mut Vec<LiveEdit>,
) -> Result<(), NeedsBuild> {
    let (old, new) = (was.span().slice(built.src()), is.span().slice(now.src()));
    if old == new {
        return Ok(());
    }
    let mut push = |offset: usize, code: Code| edits.push(at(built, offset, code));
    match (was, is) {
        (Slot::Class(place), _) => {
            let program =
                |literal| class_program(&string(literal)?).map_err(|e| NeedsBuild(e.to_string()));
            if string(old)? != string(new)? {
                if program(old)? == Expr::Block(Vec::new()) {
                    return Err(NeedsBuild(format!("{old} was empty")));
                }
                push(place.start, Code::Style(program(new)?));
            }
        }
        (Slot::Calls { calls: was, .. }, Slot::Calls { calls: is, .. }) => {
            calls(built, was, now, is, edits)?;
        }
        (Slot::Text { place, .. }, _) => {
            if let Some(code) = text(&string(old)?, &string(new)?)? {
                push(*place, code);
            }
        }
        (Slot::Value { place, takes, .. }, _) => {
            let program = |value| value_program(value).map_err(|e| NeedsBuild(e.to_string()));
            let (was, is) = (program(old)?, program(new)?);
            if was != is {
                if !takes.accepts(&is) {
                    return Err(NeedsBuild(format!("`{new}` is of another type")));
                }
                push(*place, Code::Value(is));
            }
        }
        (Slot::Calls { .. }, _) => {}
    }
    Ok(())
}

pub(crate) fn at(source: &Source<'_>, offset: usize, code: Code) -> LiveEdit {
    let (line, column) = crate::change::display_position(source.src(), offset);
    LiveEdit { line, column, code }
}

fn string(literal: &str) -> Result<String, NeedsBuild> {
    unescape_rust_string(literal, literal.starts_with('r')).map_err(|e| NeedsBuild(e.to_string()))
}

fn text(was: &str, now: &str) -> Result<Option<Code>, NeedsBuild> {
    let analyze = |text| analyze_unescaped_template(text).map_err(|e| NeedsBuild(e.to_string()));
    let (built, parts) = match (analyze(was)?, analyze(now)?) {
        (was, now) if was == now => return Ok(None),
        (StringAnalysis::Static(_), StringAnalysis::Static(now)) => {
            return Ok(Some(Code::Value(Expr::Str(now))));
        }
        (StringAnalysis::Dynamic(was), StringAnalysis::Static(now)) => {
            (was, vec![InterpPart::Literal(now)])
        }
        (StringAnalysis::Dynamic(was), StringAnalysis::Dynamic(now)) => (was, now.parts),
        (StringAnalysis::Static(_), StringAnalysis::Dynamic(_)) => {
            return Err(NeedsBuild(format!("\"{now}\" has an expression in it")));
        }
    };
    let holes: Vec<_> = built
        .parts
        .iter()
        .filter_map(|part| match part {
            InterpPart::Expr(hole) => Some((&hole.expr, &hole.format_spec)),
            InterpPart::Literal(_) => None,
        })
        .collect();
    let mut taken = vec![false; holes.len()];
    let part = |part: InterpPart| match part {
        InterpPart::Literal(text) => Ok(Part::Str(text)),
        InterpPart::Expr(hole) => {
            let is_same = |n: &usize| holes[*n] == (&hole.expr, &hole.format_spec);
            let can_repeat = !hole.expr.contains('(') || hole.has_reactive_read_call();
            let next = (0..holes.len()).find(|n| !taken[*n] && is_same(n));
            let n = next.or_else(|| (0..holes.len()).find(is_same).filter(|_| can_repeat));
            let n = n.ok_or_else(|| NeedsBuild(format!("`{{{}}}` is new here", hole.expr)))?;
            taken[n] = true;
            Ok(Part::Hole(n as u32))
        }
    };
    Ok(Some(Code::Text(
        parts.into_iter().map(part).collect::<Result<_, _>>()?,
    )))
}
