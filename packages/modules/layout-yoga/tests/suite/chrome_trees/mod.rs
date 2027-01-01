//! Trees with `aspect-ratio` as apps write them: both engines give every box the place that Chrome
//! gives it, on the first layout and after each change of a style.

use std::{collections::HashMap, sync::Arc};

use nativeview_engine::Viewport;
use nativeview_layout::{
    LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine, TaffyStoreLayout, TextMeasurer, TextStyle,
    replaced_intrinsic_size,
};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Transaction};
use nativeview_tables::GridTrack;
use nativeview_tables::tables::{
    AlignItems, AlignSelf, BoxSizing, Display, FlexDirection, FlexWrap, GridItem, GridLayout, GridLine, GridTracks,
    Layout, Overflow, Position, SharedTransition, TextContent, Visual,
};

use crate::require::require_yoga_or_skip;

const TREES: &str = include_str!("ratio_trees.txt");
/// At this scale a position is rounded to an eighth, so the numbers of Chrome can be compared.
const WINDOW: Viewport = Viewport { width: 400.0, height: 800.0, scale_factor: 8.0 };
const TOLERANCE: f32 = 0.2;

type Rect = [f32; 4];

struct Node<'a> {
    depth: usize,
    kind: Vec<&'a str>,
    /// Before and after the change.
    styles: [&'a str; 2],
    rects: [Rect; 2],
}

struct Tree<'a> {
    name: &'a str,
    yoga_only: bool,
    nodes: Vec<Node<'a>>,
}

fn num(text: &str) -> f32 {
    text.parse().expect("a number")
}

fn parse() -> Vec<Tree<'static>> {
    let mut trees: Vec<Tree<'static>> = Vec::new();
    for line in TREES.lines().filter(|l| !l.is_empty() && !l.starts_with("//")) {
        if let Some(title) = line.strip_prefix("# ") {
            let (name, yoga_only) = title.strip_suffix(" yoga").map_or((title, false), |name| (name, true));
            trees.push(Tree { name, yoga_only, nodes: Vec::new() });
            continue;
        }
        let text = line.trim_start();
        let mut parts = text.split(" | ");
        let (kind, style) = parts.next().map(|head| head.split_once(' ').unwrap_or((head, ""))).expect("a box");
        let (before, after) = style.split_once("=> ").unwrap_or((style, style));
        let mut rect = || -> Option<Rect> {
            let values: Vec<f32> = parts.next()?.split(' ').map(num).collect();
            Some(values.try_into().expect("x y width height"))
        };
        let first = rect().expect("the rectangle of Chrome");
        let second = rect().unwrap_or(first);
        trees.last_mut().expect("a name above the boxes").nodes.push(Node {
            depth: (line.len() - text.len()) / 2,
            kind: kind.split(':').collect(),
            styles: [before, after],
            rects: [first, second],
        });
    }
    trees
}

fn length(text: &str) -> Length {
    text.strip_suffix('%').map_or_else(|| Length::points(num(text)), |percent| Length::percent(num(percent)))
}

fn tracks(text: &str) -> GridTracks {
    GridTracks::new(text.split(',').map(|track| match track.strip_suffix("fr") {
        Some(share) => GridTrack::fr(num(share)),
        None if track == "auto" => GridTrack::Auto,
        None => GridTrack::px(num(track)),
    }).collect::<Vec<_>>())
}

/// Writes `style` over the one before it, which may have set a size that is now gone.
fn apply(tx: &mut Transaction<'_>, id: NodeId, style: &str) {
    tx.edit::<Layout>(id)
        .flex_direction(FlexDirection::Column)
        .box_sizing(BoxSizing::BorderBox)
        .position(Position::Relative)
        .width(Length::AUTO)
        .height(Length::AUTO)
        .aspect_ratio(None);
    for word in style.split_whitespace() {
        let (key, value) = word.split_once('=').unwrap_or((word, ""));
        if let "ov" | "cols" | "rows" | "rspan" = key {
            match key {
                "ov" => {
                    let _ = tx.edit::<Visual>(id).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
                }
                "cols" => {
                    let _ = tx.edit::<GridLayout>(id).template_columns(Some(&tracks(value)));
                }
                "rows" => {
                    let _ = tx.edit::<GridLayout>(id).template_rows(Some(&tracks(value)));
                }
                _ => {
                    let _ = tx.edit::<GridItem>(id).row_end(GridLine::Span(value.parse().expect("a span")));
                }
            }
            continue;
        }
        let l = tx.edit::<Layout>(id);
        let _ = match key {
            "w" => l.width(length(value)),
            "h" => l.height(length(value)),
            "minw" => l.min_width(length(value)),
            "minh" => l.min_height(length(value)),
            "maxw" => l.max_width(length(value)),
            "maxh" => l.max_height(length(value)),
            "ar" => l.aspect_ratio(Some(num(value))),
            "basis" => l.flex_basis(length(value)),
            "grow" => l.flex_grow(num(value)),
            "shrink" => l.flex_shrink(num(value)),
            "gap" => l.row_gap(length(value)).column_gap(length(value)),
            "p" => {
                let p = length(value);
                l.padding_left(p).padding_right(p).padding_top(p).padding_bottom(p)
            }
            "ml" => l.margin_left(length(value)),
            "il" => l.inset_left(length(value)),
            "it" => l.inset_top(length(value)),
            "ib" => l.inset_bottom(length(value)),
            "grid" => l.display(Display::Grid),
            "wrap" => l.flex_wrap(FlexWrap::Wrap),
            "cb" => l.box_sizing(BoxSizing::ContentBox),
            _ => match word {
                "dir=row" => l.flex_direction(FlexDirection::Row),
                "ai=start" => l.align_items(AlignItems::FlexStart),
                "ai=center" => l.align_items(AlignItems::Center),
                "as=center" => l.align_self(AlignSelf::Center),
                "pos=abs" => l.position(Position::Absolute),
                "pos=fixed" => l.position(Position::Fixed),
                _ => unreachable!("unknown style `{word}`"),
            },
        };
    }
}

struct Images(HashMap<NodeId, (f32, f32)>);
impl LeafMeasureHook for Images {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let (w, h) = *self.0.get(&ctx.node)?;
        replaced_intrinsic_size(w, h, ctx.known_dimensions, ctx.aspect_ratio)
    }
}

/// Lays out a text that says `<words>:<width of a word>`.
struct Words;
impl TextMeasurer for Words {
    fn measure(&self, text: &str, _: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        let (words, width) = text.split_once(':').expect("words:width");
        let (words, width) = (num(words), num(width));
        let in_line = max_width.map_or(words, |max| ((max + 0.01) / width).floor().clamp(1.0, words));
        (in_line * width, (words / in_line).ceil() * 20.0)
    }
}

/// Lays out `tree` with the style before (0) or after (1) the change, for each of `steps`.
fn check(tree: &Tree<'_>, steps: &[usize], engine: &str, layout: &mut dyn StoreLayoutEngine, wrong: &mut Vec<String>) {
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut images = HashMap::new();
    let ids: Vec<NodeId> = {
        let mut tx = store.tx();
        let ids: Vec<_> = tree.nodes.iter().map(|_| tx.create()).collect();
        let mut children = vec![Vec::new(); ids.len()];
        let mut open: Vec<usize> = Vec::new();
        for (i, node) in tree.nodes.iter().enumerate() {
            open.truncate(node.depth);
            if let Some(&parent) = open.last() {
                children[parent].push(ids[i]);
            }
            open.push(i);
            match node.kind[..] {
                ["img", w, h] => {
                    images.insert(ids[i], (num(w), num(h)));
                    let _ = tx.edit::<SharedTransition>(ids[i]);
                }
                ["txt", words, width] => {
                    let _ = tx.edit::<TextContent>(ids[i]).text(format!("{words}:{width}").as_str());
                }
                _ => {}
            }
            apply(&mut tx, ids[i], node.styles[steps[0]]);
        }
        for (&id, children) in ids.iter().zip(&children) {
            if !children.is_empty() {
                tx.set_children(id, children);
            }
        }
        tx.set_children(NodeId::ROOT, &ids[..1]);
        tx.commit_into(&mut changes);
        ids
    };
    layout.set_text_measurer(Arc::new(Words));
    layout.register_measure_hook(SharedTransition::slot(), Arc::new(Images(images)));
    for (round, &step) in steps.iter().enumerate() {
        if round > 0 {
            changes = ChangeSet::default();
            let mut tx = store.tx();
            for (node, &id) in tree.nodes.iter().zip(&ids).filter(|(node, _)| node.styles[0] != node.styles[1]) {
                apply(&mut tx, id, node.styles[step]);
            }
            tx.commit_into(&mut changes);
        }
        layout.sync_changes(&store, &changes);
        layout.compute_layout(&store, NodeId::ROOT, WINDOW);
        for (i, (node, &id)) in tree.nodes.iter().zip(&ids).enumerate() {
            let r = layout.layout_of(id).expect("laid out");
            let got = [r.x, r.y, r.width, r.height];
            let chrome = node.rects[step];
            if got.iter().zip(chrome).any(|(a, b)| (a - b).abs() > TOLERANCE) {
                wrong.push(format!(
                    "{} in {engine}, steps {:?}: box {i} ({}) is {got:?}, in Chrome {chrome:?}",
                    tree.name,
                    &steps[..=round],
                    node.styles[step],
                ));
            }
        }
    }
}

#[test]
fn ratio_boxes_are_where_chrome_puts_them() {
    let yoga = require_yoga_or_skip();
    let trees = parse();
    assert!(trees.len() > 30, "the file holds the trees");
    let mut wrong = Vec::new();
    for tree in &trees {
        let grid = tree.nodes.iter().any(|node| node.styles[0].split(' ').any(|word| word == "grid"));
        for steps in [&[0, 1, 0, 1][..], &[1, 0][..]] {
            if !tree.yoga_only {
                check(tree, steps, "Taffy", &mut TaffyStoreLayout::new(), &mut wrong);
            }
            if yoga && !grid {
                check(tree, steps, "Yoga", &mut YogaLayoutEngine::new().expect("yoga"), &mut wrong);
            }
        }
    }
    assert!(wrong.is_empty(), "{} boxes differ:\n{}", wrong.len(), wrong.join("\n"));
}
