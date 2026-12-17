//! [`TransitionText`]: a text whose content changes animate per character, composed from
//! [`Presence`], enter/exit poses, FLIP layout projection, a one-cell grid, and the stagger — so
//! every host draws it with the primitives it already renders (text, translation, opacity, clip).

use core::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::FlexAlign;
use nativeview_interop::traits::{use_trait, ReducedMotion};
use nativeview_reactive::{create_effect, on_cleanup, untrack, LocalSignal, Memo, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap, Overflow, TextContent, WhiteSpace};
use nativeview_tables::GridTrackPlacement;
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    table_fn, use_node_rect, use_node_ref, AnyView, AriaProps, ChildTarget, IntoProp,
    IntoTextProp, MountCx, Node, OptTextProp, Prop, Text, TextProp, View,
};
use nativeview_engine::LayoutRect;

use super::diff::{counts_up, GlyphDiff, SlotChange, SlotId};
use super::spec::{ContentTransition, ContentTransitionKind, NumericDirection};
use crate::pose::MotionPose;
use crate::presence::{EnterExitPreset, Presence, PresenceMode};
use crate::view_ext::NodeMotionExt;

/// A text whose content changes animate per character ([`ContentTransition`]).
///
/// Each character is laid out on its own, so changed characters can move while the others stay;
/// unchanged characters glide to their new place when the width changes. The text is made of
/// segments, each with its own style (e.g. superscript cents after the whole amount); every
/// segment is aligned with its previous content separately. Assistive technology reads the whole
/// current text as one label and never the characters in flight.
///
/// ```rust
/// use nativeview_motion::content::{ContentTransition, TransitionText};
/// use nativeview_reactive::LocalSignal;
/// use nativeview_style::TypedStyle;
/// use nativeview_view::ReactiveSurface;
///
/// let _store = ReactiveSurface::render_to_store(|| {
///     let pence = LocalSignal::new(3250u32);
///     TransitionText::new(move || format!("£{}", pence.get() / 100), ContentTransition::numeric())
///         .segment(move || format!(".{:02}", pence.get() % 100), TypedStyle::new().superscript())
///         .value(move || f64::from(pence.get()))
///         .style(TypedStyle::new().font_size(44.0).tabular_nums())
/// });
/// ```
pub struct TransitionText {
    transition: ContentTransition,
    segments: Vec<Segment>,
    value: Option<Prop<f64>>,
    style: Option<Prop<TypedStyle>>,
    test_id: OptTextProp,
}

struct Segment {
    text: TextProp,
    style: Option<TypedStyle>,
}

impl TransitionText {
    /// A text of one unstyled segment.
    pub fn new<M>(text: impl IntoTextProp<M>, transition: ContentTransition) -> Self {
        Self {
            transition,
            segments: vec![Segment { text: text.into_text_prop(), style: None }],
            value: None,
            style: None,
            test_id: OptTextProp::default(),
        }
    }

    /// Appends a segment drawn with `style` (on top of the text's own style).
    #[must_use]
    pub fn segment<M>(mut self, text: impl IntoTextProp<M>, style: TypedStyle) -> Self {
        self.segments.push(Segment { text: text.into_text_prop(), style: Some(style) });
        self
    }

    /// The number the text shows; with [`NumericDirection::Auto`] digits roll up when it grows
    /// and down when it shrinks (without it, the digits decide, see [`super::counts_up`]).
    #[must_use]
    pub fn value<M>(mut self, value: impl IntoProp<f64, M>) -> Self {
        self.value = Some(value.into_prop());
        self
    }

    /// Style of the text (font, color, alignment of the characters as a flex row).
    #[must_use]
    pub fn style<M>(mut self, style: impl IntoProp<TypedStyle, M>) -> Self {
        self.style = Some(style.into_prop());
        self
    }

    /// Test identifier of the text's container.
    #[must_use]
    pub fn test_id<M>(mut self, id: impl nativeview_view::IntoOptTextProp<M>) -> Self {
        self.test_id = id.into_opt_text_prop();
        self
    }
}

/// One aligned segment: its diff, the slot list [`Presence`] renders, and each slot's glyph.
struct SegmentState {
    diff: RefCell<GlyphDiff>,
    slots: LocalSignal<Vec<SlotItem>>,
    glyphs: RefCell<HashMap<SlotId, LocalSignal<String>>>,
    style: Option<TypedStyle>,
}

#[derive(Clone)]
struct SlotItem {
    id: SlotId,
    glyph: String,
    /// Whether the slot appeared after the first render (its glyph animates in).
    animate: bool,
}

/// What the current change animates, read by the presets when nodes enter and exit.
struct Change {
    transition: ContentTransition,
    up: Cell<bool>,
    /// Start delay of each changed slot (`(segment, slot)`).
    delays: RefCell<HashMap<(usize, SlotId), u32>>,
    rect: ReadSignal<Option<LayoutRect>>,
    /// `prefers-reduced-motion`: nothing moves, changed characters cross-fade.
    reduced: Memo<bool>,
}

impl Change {
    fn delay(&self, key: (usize, SlotId)) -> u32 {
        self.delays.borrow().get(&key).copied().unwrap_or(0)
    }

    fn timed(&self, preset: EnterExitPreset, delay: u32) -> EnterExitPreset {
        let t = &self.transition;
        let preset = match t.spring {
            Some(spring) => preset.spring(spring),
            None => preset.duration_ms(t.duration).easing(t.easing),
        };
        preset.delay_ms(delay)
    }

    /// Opacity enter/exit (kept under reduced motion: a cross-fade).
    fn fade(&self, delay: u32) -> EnterExitPreset {
        self.timed(EnterExitPreset::pose(MotionPose::new().opacity(0.0), 0), delay).reduced_motion_instant(false)
    }

    /// Vertical roll by one line: enter from below when counting up, exit upwards (`None` for
    /// other kinds and under reduced motion).
    fn roll(&self, enter: bool, delay: u32) -> Option<EnterExitPreset> {
        if self.transition.kind != ContentTransitionKind::Numeric || untrack(|| self.reduced.get()) {
            return None;
        }
        let line = untrack(|| self.rect.with(|r| r.map_or(0.0, |r| r.height)));
        let below = if self.up.get() { line } else { -line };
        let y = if enter { below } else { -below };
        let pose = MotionPose::new().transform(Transform2D::translate(0.0, y));
        Some(self.timed(EnterExitPreset::pose(pose, 0), delay).reduced_motion_instant(true))
    }
}

/// Zero-width text of the paragraph's own font ahead of each glyph: every glyph's line box is
/// as tall as the text's (CSS strut), so all glyphs share one baseline and raised or lowered
/// segments (superscripts) stay inside their box.
const STRUT: &str = "\u{200B}";

/// `white-space: pre` paragraph root holding one glyph.
fn glyph_root() -> Node {
    Node::new()
        .with(table_fn(|tx, node| {
            tx.edit::<TextContent>(node).text(STRUT);
        }))
        .style(TypedStyle::new().white_space(WhiteSpace::Pre))
}

fn glyph_view(change: &Rc<Change>, key: (usize, SlotId), glyph: &str, animate: bool, style: Option<&TypedStyle>) -> AnyView {
    let kind = change.transition.kind;
    let text = match style {
        Some(style) => Text(glyph.to_owned()).style(style.clone()),
        None => Text(glyph.to_owned()),
    };
    let mut fader = glyph_root().child(text);
    // Every glyph of a slot sits in the slot's one grid cell, so the leaving and the arriving
    // glyph overlap without measuring or pinning either.
    let mut roller = Node::new().style(TypedStyle::new().grid_row(GridTrackPlacement::line(1)).grid_column(GridTrackPlacement::line(1)));
    if kind != ContentTransitionKind::Identity {
        let delay = change.delay(key);
        if animate {
            fader = fader.entering(change.fade(delay));
            if let Some(roll) = change.roll(true, delay) {
                roller = roller.entering(roll);
            }
        }
        let c = Rc::clone(change);
        fader = fader.exiting_with(move || Some(c.fade(c.delay(key))));
        if kind == ContentTransitionKind::Numeric {
            let c = Rc::clone(change);
            roller = roller.exiting_with(move || c.roll(false, c.delay(key)));
        }
    }
    AnyView::new(roller.child(fader))
}

fn slot_view(change: &Rc<Change>, seg_idx: usize, seg: &Rc<SegmentState>, item: SlotItem) -> AnyView {
    let key = (seg_idx, item.id);
    let glyph = LocalSignal::new(item.glyph);
    seg.glyphs.borrow_mut().insert(item.id, glyph);
    let s = Rc::clone(seg);
    on_cleanup(move || {
        s.glyphs.borrow_mut().remove(&item.id);
    });
    let kind = change.transition.kind;
    // A one-cell grid clipped to its line: a rolling glyph slides out of view like an odometer
    // digit.
    let mut slot = Node::new()
        .style(TypedStyle::new().display_grid().overflow_y(Overflow::Clip))
        .aria(AriaProps::new().hidden(true));
    if matches!(kind, ContentTransitionKind::Numeric | ContentTransitionKind::Interpolate) {
        slot = slot.layout_position();
    }
    if kind != ContentTransitionKind::Identity {
        let c = Rc::clone(change);
        slot = slot.exiting_with(move || Some(c.fade(c.delay(key))));
    }
    let (c, s) = (Rc::clone(change), Rc::clone(seg));
    // The first glyph animates only when the slot itself is new; later ones always do.
    let first = Cell::new(!item.animate);
    AnyView::new(slot.child(Presence::match_key(PresenceMode::Sync, glyph, move |g: &String| {
        let animate = !first.replace(false);
        glyph_view(&c, key, g, animate, s.style.as_ref())
    })))
}

/// Applies one content change: aligns every segment, decides the direction and the delays, then
/// updates the slot lists and glyphs (which [`Presence`] turns into enters and exits).
fn apply(change: &Change, segs: &[Rc<SegmentState>], texts: &[String], value: Option<f64>, last_value: &Cell<Option<f64>>, label: LocalSignal<String>) {
    let old_full: String = segs.iter().map(|s| s.diff.borrow().text().to_owned()).collect();
    let mut any = false;
    for (seg, text) in segs.iter().zip(texts) {
        any |= seg.diff.borrow_mut().update(text);
    }
    let previous_value = last_value.replace(value);
    if !any {
        return;
    }
    let new_full: String = texts.concat();
    change.up.set(match change.transition.direction {
        NumericDirection::Up => true,
        NumericDirection::Down => false,
        NumericDirection::Auto => match (previous_value, value) {
            (Some(a), Some(b)) => b >= a,
            _ => counts_up(&old_full, &new_full),
        },
    });
    // Changed slots in text order (removed ones where they stood), staggered.
    let mut order = Vec::new();
    for (k, seg) in segs.iter().enumerate() {
        let diff = seg.diff.borrow();
        let mut removed = diff.removed().iter().peekable();
        for (i, slot) in diff.slots().iter().enumerate() {
            while let Some(&(id, _)) = removed.next_if(|r| r.1 == i) {
                order.push((k, id));
            }
            if slot.change != SlotChange::Kept {
                order.push((k, slot.id));
            }
        }
        order.extend(removed.map(|&(id, _)| (k, id)));
    }
    {
        let mut delays = change.delays.borrow_mut();
        delays.clear();
        let n = order.len();
        delays.extend(order.iter().enumerate().map(|(i, &key)| (key, change.transition.stagger.delay_for(i, n))));
    }
    for seg in segs {
        let diff = seg.diff.borrow();
        for slot in diff.slots().iter().filter(|s| s.change == SlotChange::Replaced) {
            if let Some(sig) = seg.glyphs.borrow().get(&slot.id) {
                sig.set(diff.glyph(slot).to_owned());
            }
        }
        if !diff.removed().is_empty() || diff.slots().iter().any(|s| s.change == SlotChange::Inserted) {
            seg.slots.set(slot_items(&diff, true));
        }
    }
    label.set(new_full);
}

fn slot_items(diff: &GlyphDiff, animate: bool) -> Vec<SlotItem> {
    diff.slots()
        .iter()
        .map(|s| SlotItem { id: s.id, glyph: diff.glyph(s).to_owned(), animate: animate && s.change == SlotChange::Inserted })
        .collect()
}

impl View for TransitionText {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Self { transition, segments, value, style, test_id } = self;
        let node_ref = use_node_ref();
        let change = Rc::new(Change {
            transition,
            up: Cell::new(true),
            delays: RefCell::default(),
            rect: use_node_rect(node_ref),
            reduced: Memo::new(use_trait::<ReducedMotion>),
        });
        let mut texts: Vec<String> = Vec::with_capacity(segments.len());
        let mut segs = Vec::with_capacity(segments.len());
        let mut sources = Vec::with_capacity(segments.len());
        for Segment { text, style } in segments {
            let initial = untrack(|| text.with_str(str::to_owned));
            let mut diff = GlyphDiff::new(transition.alignment());
            diff.update(&initial);
            let slots = LocalSignal::new(slot_items(&diff, false));
            segs.push(Rc::new(SegmentState { diff: RefCell::new(diff), slots, glyphs: RefCell::default(), style }));
            texts.push(initial);
            sources.push(text);
        }
        let label = LocalSignal::new(texts.concat());
        let last_value = Rc::new(Cell::new(value.as_ref().map(|v| untrack(|| v.get()))));
        let (c, s) = (Rc::clone(&change), segs.clone());
        let scratch = RefCell::new(texts);
        create_effect(move || {
            let mut texts = scratch.borrow_mut();
            for (out, src) in texts.iter_mut().zip(&sources) {
                src.with_str(|t| {
                    if out != t {
                        out.clear();
                        out.push_str(t);
                    }
                });
            }
            let value = value.as_ref().map(Prop::get);
            untrack(|| apply(&c, &s, &texts, value, &last_value, label));
        });

        let mut row = Node::new()
            .node_ref(node_ref)
            .test_id(test_id)
            .aria(AriaProps::new().role(AriaRole::Text).label(label))
            .style(move || {
                let base = TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::NoWrap)
                    .align_items(FlexAlign::Baseline);
                base.merge_opt(style.as_ref().map(Prop::get).as_ref())
            });
        for (k, seg) in segs.into_iter().enumerate() {
            let c = Rc::clone(&change);
            let s = Rc::clone(&seg);
            row = row.child(Presence::for_keyed(PresenceMode::Sync, seg.slots, |item: &SlotItem| item.id, move |item| {
                slot_view(&c, k, &s, item)
            }));
        }
        row.mount(cx, target);
    }
}
