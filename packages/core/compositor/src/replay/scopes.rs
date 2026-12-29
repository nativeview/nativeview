//! Deferred paint scopes shared by every [`ReplaySink`](super::ReplaySink) that opens real groups
//! (`Canvas` layers, `<g>` elements): a scope is opened only when something paints inside it, so
//! empty or culled subtrees allocate and emit nothing.

use nativeview_engine::LayoutRect;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{BlendMode, CornerCurve, FadingEdgeExtents};

use super::sink::{InlineStack, INLINE_DEPTH};

const INLINE_SHAPE_DEPTH: usize = 16;

/// One pending or open paint scope. `F` is the renderer's filter payload.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DeferredScope<F> {
    /// Group opacity.
    Opacity(f32),
    /// 2D affine transform.
    Transform([f32; 6]),
    /// 4×4 projective transform.
    Transform3D([f32; 16]),
    /// Rounded-rectangle clip.
    Clip(LayoutRect, f32, CornerCurve),
    /// `clip-path` / `border-shape` clip: `(rect, slot for [`DeferredScopes::shape`], inset_px)`.
    ShapeClip(LayoutRect, u32, f32),
    /// Fading-edge mask.
    FadingEdge(LayoutRect, FadingEdgeExtents),
    /// `filter` group.
    Filter(F),
    /// `mix-blend-mode` group.
    BlendMode(BlendMode),
    /// `mask-image` group: `(rect, renderer mask slot)`.
    MaskImage(LayoutRect, u32),
    /// Zero-`saveLayer` cutout difference clip: `(rect, start_slot, shape_count)` into `shapes`.
    CutoutClip(LayoutRect, u32, u32),
}

impl<F> Default for DeferredScope<F> {
    fn default() -> Self {
        Self::Opacity(1.0)
    }
}

/// A scope removed by [`DeferredScopes::pop`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoppedScope<F> {
    /// The removed scope.
    pub scope: DeferredScope<F>,
    /// What the flush callback returned for it, or `None` when it was never opened.
    pub opened: Option<u8>,
}

/// Stack of [`DeferredScope`]s split into an open prefix and a pending rest. Inline up to 64 scopes
/// and 16 shapes; deeper stacks spill once and keep their capacity.
pub struct DeferredScopes<F: Copy> {
    /// Each scope with what opening it returned (meaningful below `flushed`).
    scopes: InlineStack<(DeferredScope<F>, u8), INLINE_DEPTH>,
    flushed: usize,
    shapes: InlineStack<BoxShape, INLINE_SHAPE_DEPTH>,
}

impl<F: Copy> Default for DeferredScopes<F> {
    fn default() -> Self {
        Self::new()
    }
}

impl<F: Copy> DeferredScopes<F> {
    /// Creates an empty stack without heap allocations.
    #[inline]
    pub fn new() -> Self {
        Self { scopes: InlineStack::new(), flushed: 0, shapes: InlineStack::new() }
    }

    /// Drops every scope, keeping spilled capacity.
    pub fn clear(&mut self) {
        self.scopes.clear();
        self.shapes.clear();
        self.flushed = 0;
    }

    /// Number of scopes, open and pending.
    #[inline]
    pub fn len(&self) -> usize {
        self.scopes.len()
    }

    /// Whether no scope is on the stack.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Pushes a pending scope.
    #[inline]
    pub fn push(&mut self, scope: DeferredScope<F>) {
        self.scopes.push((scope, 0));
    }

    /// Pushes a clip to `shape` anchored at `rect`, inset along its normals by `inset_px` (`0` for
    /// `clip-path`, the border width for a `border-shape` overflow clip).
    #[inline]
    pub fn push_shape_clip(&mut self, rect: LayoutRect, shape: &BoxShape, inset_px: f32) {
        let slot = self.shapes.len() as u32;
        self.shapes.push(shape.clone());
        self.push(DeferredScope::ShapeClip(rect, slot, inset_px));
    }

    /// The shape of a [`DeferredScope::ShapeClip`] on this stack.
    #[inline]
    pub fn shape(&self, slot: u32) -> &BoxShape {
        self.shapes.get(slot as usize).expect("ShapeClip slot is on the stack")
    }

    /// Pushes a zero-`saveLayer` cutout clip punching `shapes` out of `rect`.
    #[inline]
    pub fn push_cutout_clip(&mut self, rect: LayoutRect, shapes: &[BoxShape]) {
        let start = self.shapes.len() as u32;
        for shape in shapes {
            self.shapes.push(shape.clone());
        }
        self.push(DeferredScope::CutoutClip(rect, start, shapes.len() as u32));
    }

    /// Returns the `index`-th shape of a [`DeferredScope::CutoutClip`] starting at `start`.
    #[inline]
    pub fn cutout_shape(&self, start: u32, index: u32) -> &BoxShape {
        self.shapes
            .get((start + index) as usize)
            .expect("CutoutClip shape slot is on the stack")
    }

    /// Pending scopes from the outermost, with their stack index.
    #[inline]
    pub fn pending(&self) -> impl Iterator<Item = (usize, DeferredScope<F>)> + '_ {
        (self.flushed..self.len()).filter_map(|i| Some((i, self.scopes.get(i)?.0)))
    }

    /// Opens every pending scope below index `end` in order; `open` returns what [`Self::pop`]
    /// needs to close it.
    #[inline]
    pub fn flush_to(&mut self, end: usize, mut open: impl FnMut(DeferredScope<F>, &Self) -> u8) {
        while self.flushed < end.min(self.len()) {
            let i = self.flushed;
            let Some(&(scope, _)) = self.scopes.get(i) else { return };
            let opened = open(scope, self);
            if let Some(entry) = self.scopes.get_mut(i) {
                entry.1 = opened;
            }
            self.flushed += 1;
        }
    }

    /// Removes the innermost scope.
    #[inline]
    pub fn pop(&mut self) -> Option<PoppedScope<F>> {
        let (scope, opened) = self.scopes.pop()?;
        match scope {
            DeferredScope::ShapeClip(..) => self.shapes.discard_top(),
            DeferredScope::CutoutClip(_, _, count) => {
                for _ in 0..count {
                    self.shapes.discard_top();
                }
            }
            _ => {}
        }
        let was_open = self.flushed > self.len();
        self.flushed = self.flushed.min(self.len());
        Some(PoppedScope { scope, opened: was_open.then_some(opened) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Scopes = DeferredScopes<u32>;

    fn opened(s: &mut Scopes, end: usize) -> Vec<DeferredScope<u32>> {
        let mut seen = Vec::new();
        s.flush_to(end, |scope, _| {
            seen.push(scope);
            seen.len() as u8
        });
        seen
    }

    #[test]
    fn scopes_open_once_in_order_and_only_when_flushed() {
        let mut s = Scopes::new();
        assert_eq!(s.pop(), None);
        s.push(DeferredScope::Opacity(0.5));
        s.push(DeferredScope::Filter(7));
        assert_eq!(opened(&mut s, 1), [DeferredScope::Opacity(0.5)]);
        assert_eq!(s.pending().collect::<Vec<_>>(), [(1, DeferredScope::Filter(7))]);
        // Never opened: the renderer has nothing to close.
        assert_eq!(s.pop(), Some(PoppedScope { scope: DeferredScope::Filter(7), opened: None }));
        // An open scope is not opened again; one pushed after a pop is.
        s.push(DeferredScope::Opacity(0.2));
        assert_eq!(opened(&mut s, usize::MAX), [DeferredScope::Opacity(0.2)]);
        assert!(opened(&mut s, usize::MAX).is_empty());
        assert_eq!(s.pop().unwrap().opened, Some(1));
        assert_eq!(s.pop(), Some(PoppedScope { scope: DeferredScope::Opacity(0.5), opened: Some(1) }));
        assert!(s.is_empty());
    }

    #[test]
    fn deep_stacks_spill_and_unwind_with_their_shapes() {
        let mut s = Scopes::new();
        let circle = |r: f32| BoxShape::circle(0.0, 0.0, r);
        let rect = LayoutRect { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };
        for i in 0..200 {
            s.push_shape_clip(rect, &circle(i as f32), 0.0);
        }
        s.flush_to(usize::MAX, |scope, scopes| {
            let DeferredScope::ShapeClip(_, slot, _) = scope else { panic!("only shape clips") };
            assert_eq!(scopes.shape(slot), &circle(slot as f32));
            1
        });
        for i in (0..200u32).rev() {
            let popped = s.pop().unwrap();
            assert!(matches!(popped.scope, DeferredScope::ShapeClip(_, slot, _) if slot == i));
            assert_eq!(popped.opened, Some(1));
        }
        assert!(s.is_empty());
        s.push_shape_clip(rect, &circle(1.0), 0.0);
        s.clear();
        assert!(s.is_empty() && s.pending().next().is_none());
    }

    #[test]
    fn a_scope_opened_as_nothing_is_not_a_pending_one() {
        let mut s = Scopes::new();
        s.push(DeferredScope::Opacity(1.0));
        s.push(DeferredScope::Opacity(0.5));
        s.flush_to(1, |_, _| 0);
        s.flush_to(0, |_, _| panic!("nothing below index 0 is pending"));
        assert_eq!(s.pop().unwrap().opened, None);
        assert_eq!(s.pop().unwrap().opened, Some(0));
    }

    #[test]
    fn a_shape_slot_is_reused_after_a_pop_on_both_sides_of_the_spill() {
        let mut s = Scopes::new();
        let rect = LayoutRect { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };
        for i in 0..INLINE_SHAPE_DEPTH + 1 {
            for radius in [1.0, 2.0] {
                s.push_shape_clip(rect, &BoxShape::circle(0.0, 0.0, radius), 0.0);
                assert_eq!(s.shape(i as u32), &BoxShape::circle(0.0, 0.0, radius));
                if radius == 1.0 {
                    s.pop();
                }
            }
        }
        assert_eq!(s.len(), INLINE_SHAPE_DEPTH + 1);
    }

    #[test]
    fn cutout_clip_push_pop_preserves_shape_stack_balance_across_spill() {
        let mut s = Scopes::new();
        let rect = LayoutRect { x: 10.0, y: 20.0, width: 100.0, height: 80.0 };
        let c1 = BoxShape::circle(0.25, 0.5, 0.1);
        let c2 = BoxShape::circle(0.75, 0.5, 0.15);
        let c3 = BoxShape::circle(0.5, 0.5, 0.2);

        s.push_shape_clip(rect, &c3, 2.0);
        // Push enough multi-shape cutout scopes to force spill past INLINE_SHAPE_DEPTH.
        for _ in 0..INLINE_SHAPE_DEPTH {
            s.push_cutout_clip(rect, &[c1.clone(), c2.clone()]);
        }
        s.flush_to(usize::MAX, |scope, scopes| match scope {
            DeferredScope::ShapeClip(_, slot, _) => {
                assert_eq!(scopes.shape(slot), &c3);
                1
            }
            DeferredScope::CutoutClip(r, start, count) => {
                assert_eq!(r, rect);
                assert_eq!(count, 2);
                assert_eq!(scopes.cutout_shape(start, 0), &c1);
                assert_eq!(scopes.cutout_shape(start, 1), &c2);
                1
            }
            other => panic!("unexpected scope {other:?}"),
        });
        for _ in 0..INLINE_SHAPE_DEPTH {
            let popped = s.pop().expect("cutout pop");
            assert!(matches!(popped.scope, DeferredScope::CutoutClip(_, _, 2)));
            assert_eq!(popped.opened, Some(1));
        }
        let popped = s.pop().expect("shape pop");
        assert!(matches!(popped.scope, DeferredScope::ShapeClip(_, 0, _)));
        assert_eq!(popped.opened, Some(1));
        assert!(s.is_empty());

        // Subsequent push starts cleanly at slot 0 (no leaked shape slots).
        s.push_cutout_clip(rect, std::slice::from_ref(&c3));
        s.flush_to(usize::MAX, |scope, scopes| {
            let DeferredScope::CutoutClip(_, start, count) = scope else { panic!("expected cutout") };
            assert_eq!((start, count), (0, 1));
            assert_eq!(scopes.cutout_shape(start, 0), &c3);
            1
        });
        assert!(s.pop().is_some());
        assert!(s.is_empty());
    }
}
