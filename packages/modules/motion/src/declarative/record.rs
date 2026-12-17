//! [`MotionOverride`]: a node's composed motion override, the scalar channels of a
//! [`NodePublishOverride`] plus the resource-valued channels (corner shape, filter lists) that
//! publish as resource overrides.

use core::ops::{Deref, DerefMut};

use nativeview_engine::{
    NodePublishOverride, ScenePublishOverrides, OVERRIDE_RESOURCES, OVERRIDE_RES_BACKDROP_FILTER,
    OVERRIDE_RES_BORDER_SHAPE, OVERRIDE_RES_FILTER,
};
use nativeview_engine::PublishOverrideSink;
use nativeview_store::{FlatResource, NodeId};
use nativeview_tables::filter::{FilterList, FilterListRes};
use nativeview_tables::shape::{BoxShapeRes, RectShape};

/// A node's motion override: `ov` plus the resource-valued channels. While any of them is set,
/// `ov.mask` carries [`OVERRIDE_RESOURCES`] so settle groups and visual dirtiness see them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MotionOverride {
    pub(crate) ov: NodePublishOverride,
    /// In-flight rect-like border shape.
    pub(crate) corners: Option<RectShape>,
    /// In-flight `filter` list.
    pub(crate) filter: Option<FilterList>,
    /// In-flight `backdrop-filter` list.
    pub(crate) backdrop_filter: Option<FilterList>,
}

impl MotionOverride {
    /// An empty override of `node`.
    #[inline]
    pub(crate) const fn new(node: NodeId) -> Self {
        Self { ov: NodePublishOverride::new(node), corners: None, filter: None, backdrop_filter: None }
    }

    /// Sets the in-flight border shape.
    #[inline]
    pub(crate) fn set_corners(&mut self, shape: RectShape) {
        self.corners = Some(shape);
        self.ov.mask |= OVERRIDE_RESOURCES;
    }

    /// Sets the in-flight `filter` (`backdrop == false`) or `backdrop-filter` list.
    #[inline]
    pub(crate) fn set_filter(&mut self, backdrop: bool, list: FilterList) {
        *if backdrop { &mut self.backdrop_filter } else { &mut self.filter } = Some(list);
        self.ov.mask |= OVERRIDE_RESOURCES;
    }

    /// Emits the scalar override and one resource override per resource channel through a C-ABI
    /// sink, encoding payloads into `scratch` (zero allocations once it has grown).
    pub(crate) fn emit(&self, sink: &mut PublishOverrideSink<'_>, scratch: &mut Vec<u32>) {
        let node = self.ov.node;
        let mut ov = self.ov;
        ov.mask &= !OVERRIDE_RESOURCES;
        if ov.mask != 0 {
            sink.emit(&ov);
        }
        if let Some(shape) = self.corners {
            sink.emit_resource(node, OVERRIDE_RES_BORDER_SHAPE, BoxShapeRes::KIND.0, shape.to_words().as_slice());
        }
        for (field, list) in [(OVERRIDE_RES_FILTER, self.filter), (OVERRIDE_RES_BACKDROP_FILTER, self.backdrop_filter)] {
            if let Some(list) = list {
                scratch.clear();
                FilterListRes::encode(&list, scratch);
                sink.emit_resource(node, field, FilterListRes::KIND.0, scratch);
            }
        }
    }

    /// Appends the scalar override and one resource override per resource channel to `out`.
    pub(crate) fn push_into(&self, out: &mut ScenePublishOverrides) {
        let node = self.ov.node;
        let mut ov = self.ov;
        ov.mask &= !OVERRIDE_RESOURCES;
        if ov.mask != 0 {
            out.entries.push(ov);
        }
        if let Some(shape) = self.corners {
            out.push_resource::<BoxShapeRes>(node, OVERRIDE_RES_BORDER_SHAPE, |w| {
                w.extend_from_slice(shape.to_words().as_slice());
            });
        }
        for (field, list) in [(OVERRIDE_RES_FILTER, self.filter), (OVERRIDE_RES_BACKDROP_FILTER, self.backdrop_filter)] {
            if let Some(list) = list {
                out.push_resource::<FilterListRes>(node, field, |w| FilterListRes::encode(&list, w));
            }
        }
    }
}

impl From<NodePublishOverride> for MotionOverride {
    #[inline]
    fn from(ov: NodePublishOverride) -> Self {
        Self { ov, corners: None, filter: None, backdrop_filter: None }
    }
}

impl Deref for MotionOverride {
    type Target = NodePublishOverride;

    #[inline]
    fn deref(&self) -> &NodePublishOverride {
        &self.ov
    }
}

impl DerefMut for MotionOverride {
    #[inline]
    fn deref_mut(&mut self) -> &mut NodePublishOverride {
        &mut self.ov
    }
}
