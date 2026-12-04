//! Declarative Shadow DOM live streaming boundaries ([`LiveSlot`] and [`LiveInputSlot`])
//! built directly on `nativeview_web_html::view::StreamBoundaryView` so one `nativeview-view`
//! tree serves local-first multiplayer AND 0-JS HTML DSD streaming.

use nativeview_style::TypedStyle;
use nativeview_view::{
    ChildTarget, IntoOptTextProp, IntoProp, IntoTextProp, Modifier, MountCx, View,
};
pub use nativeview_web_html::view::{NvStreamSlot, StreamBoundaryView, StreamSlot};
pub use nativeview_web_html::{
    StreamBoundary, StreamSlotRole, NV_STREAM_SLOT_ATTR, NV_STREAM_SLOT_ROLE_ATTR,
};

/// Replaceable live output slot emitting `StreamBoundary { stream_slot: id, slot_role: Some(Output) }`.
pub struct LiveSlot {
    inner: StreamBoundaryView,
}

impl LiveSlot {
    /// Creates a live replaceable output slot for `id`.
    #[inline]
    pub fn new<M>(id: impl IntoTextProp<M>) -> Self {
        Self {
            inner: StreamBoundaryView::for_slot(id, StreamSlotRole::Output),
        }
    }

    /// Appends one child [`View`] inside this live slot.
    #[inline]
    pub fn child<V: View + 'static>(mut self, child: V) -> Self {
        self.inner = self.inner.child(child);
        self
    }

    /// Appends child [`View`]s inside this live slot.
    #[inline]
    pub fn children<V: View + 'static>(mut self, children: V) -> Self {
        self.inner = self.inner.children(children);
        self
    }

    /// Applies a [`TypedStyle`] onto this live slot container.
    #[inline]
    pub fn style<M>(mut self, style: impl IntoProp<TypedStyle, M>) -> Self {
        self.inner = self.inner.style(style);
        self
    }

    /// Sets `DebugId::test_id` onto this live slot container.
    #[inline]
    pub fn test_id<M>(mut self, id: impl IntoOptTextProp<M>) -> Self {
        self.inner = self.inner.test_id(id);
        self
    }

    /// Attaches an additional [`Modifier`] onto this live slot container.
    #[inline]
    pub fn with<Mod: Modifier + 'static>(mut self, modifier: Mod) -> Self {
        self.inner = self.inner.with(modifier);
        self
    }
}

impl View for LiveSlot {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        self.inner.mount(cx, target);
    }
}

/// Stable input slot hosting active forms / inputs (never overwritten by live server-pushed
/// Light DOM updates), emitting `StreamBoundary { stream_slot: id, slot_role: Some(Input) }`.
pub struct LiveInputSlot {
    inner: StreamBoundaryView,
}

impl LiveInputSlot {
    /// Creates a stable live input slot for `id`.
    #[inline]
    pub fn new<M>(id: impl IntoTextProp<M>) -> Self {
        Self {
            inner: StreamBoundaryView::for_slot(id, StreamSlotRole::Input),
        }
    }

    /// Appends one child [`View`] inside this live input slot.
    #[inline]
    pub fn child<V: View + 'static>(mut self, child: V) -> Self {
        self.inner = self.inner.child(child);
        self
    }

    /// Appends child [`View`]s inside this live input slot.
    #[inline]
    pub fn children<V: View + 'static>(mut self, children: V) -> Self {
        self.inner = self.inner.children(children);
        self
    }

    /// Applies a [`TypedStyle`] onto this live input slot container.
    #[inline]
    pub fn style<M>(mut self, style: impl IntoProp<TypedStyle, M>) -> Self {
        self.inner = self.inner.style(style);
        self
    }

    /// Sets `DebugId::test_id` onto this live input slot container.
    #[inline]
    pub fn test_id<M>(mut self, id: impl IntoOptTextProp<M>) -> Self {
        self.inner = self.inner.test_id(id);
        self
    }

    /// Attaches an additional [`Modifier`] onto this live input slot container.
    #[inline]
    pub fn with<Mod: Modifier + 'static>(mut self, modifier: Mod) -> Self {
        self.inner = self.inner.with(modifier);
        self
    }
}

impl View for LiveInputSlot {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        self.inner.mount(cx, target);
    }
}
