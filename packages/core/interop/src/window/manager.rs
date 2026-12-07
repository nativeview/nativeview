//! Single-source [`SurfaceId`]-keyed [`WindowManager`] lifecycle state machine operating directly
//! on typed [`WindowCommand`] and [`WindowLifecycleEvent`] values (`[INV:window-manager-single-source]`).

use std::collections::BTreeMap;

use nativeview_abi::SurfaceId;

use super::{
    validate_constraints, AppPresence, FlyoutAnchor, FlyoutEdge, ManagedWindow, SceneState,
    SurfacePresentation, WindowDescriptor, WindowError, WindowFlags, WindowLifecycleEvent,
    WindowLifecycleState, WindowRect, WindowState, MAX_WINDOW_TITLE_BYTES,
};

/// Single-source [`SurfaceId`]-keyed window, panel, flyout, and headless scene lifecycle state machine.
#[derive(Debug, Default)]
pub struct WindowManager {
    windows: BTreeMap<SurfaceId, ManagedWindow>,
    focused_window: Option<SurfaceId>,
    primary_window: Option<SurfaceId>,
    presence: AppPresence,
    events: Vec<WindowLifecycleEvent>,
}

impl WindowManager {
    /// Creates an empty [`WindowManager`] with [`AppPresence::Standard`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the configured process-level [`AppPresence`] policy.
    #[inline]
    pub fn presence(&self) -> AppPresence {
        self.presence
    }

    /// Sets the configured process-level [`AppPresence`] policy.
    #[inline]
    pub fn set_presence(&mut self, presence: AppPresence) {
        self.presence = presence;
    }

    /// Resolves the live effective presence: under [`AppPresence::Adaptive`], returns
    /// [`AppPresence::Standard`] while any non-hibernated `PrimaryWindow` or `SecondaryWindow`
    /// is open, and [`AppPresence::Accessory`] once only `Headless` or flyout/panel scenes remain.
    pub fn effective_presence(&self) -> AppPresence {
        match self.presence {
            AppPresence::Standard => AppPresence::Standard,
            AppPresence::Accessory => AppPresence::Accessory,
            AppPresence::Adaptive => {
                let has_standard_scene = self.windows.values().any(|w| {
                    w.lifecycle != WindowLifecycleState::Closed
                        && w.scene_state != SceneState::Hibernated
                        && w.presentation.promotes_adaptive_presence()
                });
                if has_standard_scene {
                    AppPresence::Standard
                } else {
                    AppPresence::Accessory
                }
            }
        }
    }

    /// Returns `true` if the host should exit its event loop when no visible windows remain.
    ///
    /// Under [`AppPresence::Accessory`] or [`AppPresence::Adaptive`], closing the last visible
    /// scene or dismissing a flyout keeps the process resident until an explicit quit request
    /// (`[INV:accessory-zero-window-lifecycle]`).
    pub fn should_exit_on_last_window_closed(&self) -> bool {
        if self.visible_window_count() > 0 {
            return false;
        }
        !matches!(self.presence, AppPresence::Accessory | AppPresence::Adaptive)
    }

    /// Opens a managed window or headless scene for `surface_id` under `presentation`.
    pub fn open_window(
        &mut self,
        surface_id: SurfaceId,
        presentation: SurfacePresentation,
    ) -> Result<SurfaceId, WindowError> {
        if surface_id.is_null() {
            return Err(WindowError::InvalidDescriptor(
                "surface_id must be non-null".into(),
            ));
        }
        if self.windows.contains_key(&surface_id) {
            return Err(WindowError::SurfaceAlreadyHasWindow(surface_id));
        }
        if presentation.is_embedded() {
            return Err(WindowError::InvalidDescriptor(
                "Embedded presentation cannot open a window".into(),
            ));
        }

        if presentation.is_headless() {
            self.windows.insert(
                surface_id,
                ManagedWindow {
                    surface_id,
                    presentation,
                    descriptor: WindowDescriptor::default(),
                    parent_window: None,
                    children: Vec::new(),
                    lifecycle: WindowLifecycleState::Open,
                    scene_state: SceneState::Normal,
                    focused: false,
                    modal: false,
                    cascade_close: false,
                },
            );
            self.events.push(WindowLifecycleEvent::Opened {
                surface_id,
                bounds: WindowRect::new(0.0, 0.0, 0.0, 0.0),
                state: WindowState::Normal,
            });
            return Ok(surface_id);
        }

        let mut descriptor = presentation
            .descriptor()
            .ok_or_else(|| {
                WindowError::InvalidDescriptor("presentation requires WindowDescriptor".into())
            })?
            .clone();
        descriptor.validate()?;
        if let SurfacePresentation::AnchoredFlyout { anchor, .. } = &presentation {
            anchor.validate()?;
        }
        let parent_window = match presentation.parent_surface() {
            Some(ps) => {
                if self
                    .windows
                    .get(&ps)
                    .is_none_or(|w| {
                        w.lifecycle == WindowLifecycleState::Closed || !w.presentation.is_window()
                    })
                {
                    return Err(WindowError::ParentSurfaceNotWindow(ps));
                }
                Some(ps)
            }
            None => None,
        };
        let (modal, cascade_close) = (presentation.is_modal(), presentation.cascades_with_parent());
        if modal {
            descriptor.flags.set(WindowFlags::MODAL, true);
        }
        if matches!(
            presentation,
            SurfacePresentation::FloatingPanel {
                always_on_top: true,
                ..
            } | SurfacePresentation::PictureInPicture { .. }
        ) {
            descriptor.flags.set(WindowFlags::ALWAYS_ON_TOP, true);
        }
        let (is_primary, bounds, state) =
            (presentation.is_primary(), descriptor.bounds, descriptor.state);
        if let Some(ps) = parent_window
            && let Some(p) = self.windows.get_mut(&ps)
        {
            p.children.push(surface_id);
        }
        self.windows.insert(
            surface_id,
            ManagedWindow {
                surface_id,
                presentation,
                descriptor,
                parent_window,
                children: Vec::new(),
                lifecycle: WindowLifecycleState::Open,
                scene_state: SceneState::from(state),
                focused: false,
                modal,
                cascade_close,
            },
        );
        if is_primary {
            self.primary_window = Some(surface_id);
        }
        self.events.push(WindowLifecycleEvent::Opened {
            surface_id,
            bounds,
            state,
        });
        if state != WindowState::Hibernated {
            self.set_focus_internal(Some(surface_id));
        }
        Ok(surface_id)
    }

    /// Returns the deepest active modal child window blocking focus on `surface_id`, if any.
    pub fn active_modal_blocker(&self, surface_id: SurfaceId) -> Option<SurfaceId> {
        let win = self.windows.get(&surface_id)?;
        for &cid in win.children.iter().rev() {
            if let Some(deeper) = self.active_modal_blocker(cid) {
                return Some(deeper);
            }
            if let Some(c) = self.windows.get(&cid)
                && c.modal
                && c.lifecycle != WindowLifecycleState::Closed
                && c.scene_state != SceneState::Hibernated
            {
                return Some(cid);
            }
        }
        None
    }

    /// Moves OS focus to `surface_id`, rejecting closed, headless, hibernated, or modal-blocked targets.
    pub fn focus_window(&mut self, surface_id: SurfaceId) -> Result<(), WindowError> {
        let win = self
            .windows
            .get(&surface_id)
            .ok_or(WindowError::WindowNotFound(surface_id))?;
        if win.lifecycle == WindowLifecycleState::Closed {
            return Err(WindowError::WindowAlreadyClosed(surface_id));
        }
        if !win.presentation.is_window() {
            return Err(WindowError::InvalidDescriptor(
                "headless surface cannot receive window focus".into(),
            ));
        }
        if win.scene_state == SceneState::Hibernated {
            return Err(WindowError::InvalidDescriptor(
                "hibernated surface cannot receive window focus".into(),
            ));
        }
        if let Some(modal_child) = self.active_modal_blocker(surface_id) {
            return Err(WindowError::BlockedByModalChild {
                target: surface_id,
                modal_child,
            });
        }
        self.set_focus_internal(Some(surface_id));
        Ok(())
    }

    /// Updates the title of `surface_id` (bounded to `16 KiB`).
    pub fn set_title(&mut self, surface_id: SurfaceId, title: String) -> Result<(), WindowError> {
        if title.len() > MAX_WINDOW_TITLE_BYTES {
            return Err(WindowError::InvalidDescriptor("title too long".into()));
        }
        self.windows
            .get_mut(&surface_id)
            .ok_or(WindowError::WindowNotFound(surface_id))?
            .descriptor
            .title = title;
        Ok(())
    }

    /// Updates `surface_id`'s logical bounds at scale `1.0`, emitting `Moved`/`Resized` events.
    pub fn set_bounds(
        &mut self,
        surface_id: SurfaceId,
        bounds: WindowRect,
    ) -> Result<(), WindowError> {
        self.set_bounds_with_scale(surface_id, bounds, 1.0)
    }

    /// Updates `surface_id`'s logical bounds clamped to constraints, reporting `scale` in `Resized`.
    pub fn set_bounds_with_scale(
        &mut self,
        surface_id: SurfaceId,
        mut bounds: WindowRect,
        scale: f32,
    ) -> Result<(), WindowError> {
        bounds.validate(false)?;
        if !scale.is_finite() || scale <= 0.0 {
            return Err(WindowError::InvalidDescriptor("invalid scale".into()));
        }
        let win = self
            .windows
            .get_mut(&surface_id)
            .ok_or(WindowError::WindowNotFound(surface_id))?;
        if let Some((mw, mh)) = win.descriptor.min_size {
            bounds.width = bounds.width.max(mw);
            bounds.height = bounds.height.max(mh);
        }
        if let Some((xw, xh)) = win.descriptor.max_size {
            bounds.width = bounds.width.min(xw);
            bounds.height = bounds.height.min(xh);
        }
        let prev = win.descriptor.bounds;
        win.descriptor.bounds = bounds;
        if (prev.x - bounds.x).abs() > f32::EPSILON || (prev.y - bounds.y).abs() > f32::EPSILON {
            self.events.push(WindowLifecycleEvent::Moved {
                surface_id,
                x: bounds.x,
                y: bounds.y,
            });
        }
        if (prev.width - bounds.width).abs() > f32::EPSILON
            || (prev.height - bounds.height).abs() > f32::EPSILON
        {
            self.events.push(WindowLifecycleEvent::Resized {
                surface_id,
                width: bounds.width,
                height: bounds.height,
                scale_factor: scale,
            });
        }
        Ok(())
    }

    /// Updates minimum and maximum logical size bounds on `surface_id`.
    pub fn set_size_constraints(
        &mut self,
        surface_id: SurfaceId,
        min: Option<(f32, f32)>,
        max: Option<(f32, f32)>,
    ) -> Result<(), WindowError> {
        validate_constraints(min, max)?;
        let win = self
            .windows
            .get_mut(&surface_id)
            .ok_or(WindowError::WindowNotFound(surface_id))?;
        win.descriptor.min_size = min;
        win.descriptor.max_size = max;
        Ok(())
    }

    /// Transitions `surface_id`'s [`WindowState`] (alias for [`Self::set_scene_state`]).
    pub fn set_window_state(
        &mut self,
        surface_id: SurfaceId,
        state: WindowState,
    ) -> Result<(), WindowError> {
        self.set_scene_state(surface_id, state)
    }

    /// Transitions `surface_id`'s [`SceneState`], transferring focus if hibernated.
    pub fn set_scene_state(
        &mut self,
        surface_id: SurfaceId,
        state: SceneState,
    ) -> Result<(), WindowError> {
        let release_focus = {
            let win = self
                .windows
                .get_mut(&surface_id)
                .ok_or(WindowError::WindowNotFound(surface_id))?;
            if win.scene_state == state && win.descriptor.state == state {
                return Ok(());
            }
            win.scene_state = state;
            win.descriptor.state = state;
            state == SceneState::Hibernated
        };
        self.events
            .push(WindowLifecycleEvent::StateChanged { surface_id, state });
        self.events
            .push(WindowLifecycleEvent::SceneStateChanged { surface_id, state });
        if release_focus && self.focused_window == Some(surface_id) {
            let next = self.next_focusable_window(Some(surface_id));
            self.set_focus_internal(next);
        }
        Ok(())
    }

    /// Updates the stored anchor and preferred edge on an existing `AnchoredFlyout` surface.
    pub fn reanchor_flyout(
        &mut self,
        surface_id: SurfaceId,
        anchor: FlyoutAnchor,
        preferred_edge: FlyoutEdge,
    ) -> Result<(), WindowError> {
        anchor.validate()?;
        if let FlyoutAnchor::SurfaceRect {
            surface_id: parent_id,
            ..
        } = anchor
            && self.windows.get(&parent_id).is_none_or(|w| {
                w.lifecycle == WindowLifecycleState::Closed || !w.presentation.is_window()
            })
        {
            return Err(WindowError::ParentSurfaceNotWindow(parent_id));
        }
        let win = self
            .windows
            .get_mut(&surface_id)
            .ok_or(WindowError::WindowNotFound(surface_id))?;
        match &mut win.presentation {
            SurfacePresentation::AnchoredFlyout {
                anchor: cur_anchor,
                preferred_edge: cur_edge,
                ..
            } => {
                *cur_anchor = anchor;
                *cur_edge = preferred_edge;
                Ok(())
            }
            _ => Err(WindowError::InvalidDescriptor(
                "surface is not an AnchoredFlyout".into(),
            )),
        }
    }

    /// Toggles native titlebar/border decorations on `surface_id`.
    pub fn set_decorations(
        &mut self,
        surface_id: SurfaceId,
        decorated: bool,
    ) -> Result<(), WindowError> {
        self.windows
            .get_mut(&surface_id)
            .ok_or(WindowError::WindowNotFound(surface_id))?
            .descriptor
            .flags
            .set(WindowFlags::DECORATED, decorated);
        Ok(())
    }

    /// Toggles always-on-top floating behavior on `surface_id`.
    pub fn set_always_on_top(
        &mut self,
        surface_id: SurfaceId,
        on_top: bool,
    ) -> Result<(), WindowError> {
        self.windows
            .get_mut(&surface_id)
            .ok_or(WindowError::WindowNotFound(surface_id))?
            .descriptor
            .flags
            .set(WindowFlags::ALWAYS_ON_TOP, on_top);
        Ok(())
    }

    /// Marks `surface_id` as `ClosePending` and emits [`WindowLifecycleEvent::CloseRequested`].
    pub fn request_close(&mut self, surface_id: SurfaceId) -> Result<bool, WindowError> {
        let win = self
            .windows
            .get_mut(&surface_id)
            .ok_or(WindowError::WindowNotFound(surface_id))?;
        match win.lifecycle {
            WindowLifecycleState::Open => {
                win.lifecycle = WindowLifecycleState::ClosePending;
                self.events
                    .push(WindowLifecycleEvent::CloseRequested { surface_id });
                Ok(true)
            }
            WindowLifecycleState::ClosePending => Ok(false),
            WindowLifecycleState::Closed => Err(WindowError::WindowAlreadyClosed(surface_id)),
        }
    }

    /// Approves (`allow = true`) or cancels (`allow = false`) a pending close request on `surface_id`.
    pub fn respond_close_request(
        &mut self,
        surface_id: SurfaceId,
        allow: bool,
    ) -> Result<Vec<SurfaceId>, WindowError> {
        let win = self
            .windows
            .get_mut(&surface_id)
            .ok_or(WindowError::WindowNotFound(surface_id))?;
        if win.lifecycle != WindowLifecycleState::ClosePending {
            return Err(WindowError::NotClosePending(surface_id));
        }
        if !allow {
            win.lifecycle = WindowLifecycleState::Open;
            return Ok(Vec::new());
        }
        self.close_window(surface_id)
    }

    /// Closes `surface_id` and any cascading child windows in post-order, returning closed IDs.
    pub fn close_window(&mut self, surface_id: SurfaceId) -> Result<Vec<SurfaceId>, WindowError> {
        if !self.windows.contains_key(&surface_id) {
            return Err(WindowError::WindowNotFound(surface_id));
        }
        let mut order = Vec::new();
        self.collect_cascade_post_order(surface_id, &mut order);
        let fallback_parent = self.windows.get(&surface_id).and_then(|w| w.parent_window);
        let (mut closed, mut focus_closed) = (Vec::with_capacity(order.len()), false);
        for sid in order {
            if let Some(win) = self.windows.remove(&sid) {
                if let Some(pid) = win.parent_window
                    && let Some(p) = self.windows.get_mut(&pid)
                {
                    p.children.retain(|&c| c != sid);
                }
                for cid in &win.children {
                    if let Some(c) = self.windows.get_mut(cid) {
                        c.parent_window = None;
                    }
                }
                if self.focused_window == Some(sid) {
                    self.focused_window = None;
                    focus_closed = true;
                }
                if self.primary_window == Some(sid) {
                    self.primary_window = None;
                }
                self.events
                    .push(WindowLifecycleEvent::Closed { surface_id: sid });
                closed.push(sid);
            }
        }
        if focus_closed {
            let next = fallback_parent
                .filter(|p| {
                    self.windows.get(p).is_some_and(|w| {
                        w.presentation.is_window() && w.scene_state != SceneState::Hibernated
                    }) && self.active_modal_blocker(*p).is_none()
                })
                .or_else(|| self.next_focusable_window(None));
            self.set_focus_internal(next);
        }
        Ok(closed)
    }

    fn collect_cascade_post_order(&self, surface_id: SurfaceId, out: &mut Vec<SurfaceId>) {
        if let Some(win) = self.windows.get(&surface_id) {
            for &cid in &win.children {
                if self.windows.get(&cid).is_some_and(|c| c.cascade_close) {
                    self.collect_cascade_post_order(cid, out);
                }
            }
            out.push(surface_id);
        }
    }

    fn next_focusable_window(&self, exclude: Option<SurfaceId>) -> Option<SurfaceId> {
        self.windows
            .iter()
            .rev()
            .find_map(|(&sid, w)| {
                (Some(sid) != exclude
                    && w.presentation.is_window()
                    && w.scene_state != SceneState::Hibernated
                    && self.active_modal_blocker(sid).is_none())
                .then_some(sid)
            })
    }

    fn set_focus_internal(&mut self, next: Option<SurfaceId>) {
        if self.focused_window == next {
            return;
        }
        if let Some(prev) = self.focused_window {
            if let Some(w) = self.windows.get_mut(&prev) {
                w.focused = false;
            }
            self.events.push(WindowLifecycleEvent::Focused {
                surface_id: prev,
                focused: false,
            });
        }
        self.focused_window = next;
        if let Some(cur) = next {
            if let Some(w) = self.windows.get_mut(&cur) {
                w.focused = true;
            }
            self.events.push(WindowLifecycleEvent::Focused {
                surface_id: cur,
                focused: true,
            });
        }
    }

    /// Borrows the [`ManagedWindow`] record for `surface_id`, if present.
    #[inline]
    pub fn get(&self, surface_id: SurfaceId) -> Option<&ManagedWindow> {
        self.windows.get(&surface_id)
    }

    /// Returns `true` if `surface_id` is currently tracked by this manager.
    #[inline]
    pub fn contains(&self, surface_id: SurfaceId) -> bool {
        self.windows.contains_key(&surface_id)
    }

    /// Returns the currently focused window [`SurfaceId`], if any.
    #[inline]
    pub fn focused_window(&self) -> Option<SurfaceId> {
        self.focused_window
    }

    /// Returns the primary window [`SurfaceId`], if one is open.
    #[inline]
    pub fn primary_window(&self) -> Option<SurfaceId> {
        self.primary_window
    }

    /// Total number of managed surfaces (including any `Headless` controller or hibernated scenes).
    #[inline]
    pub fn open_window_count(&self) -> usize {
        self.windows.len()
    }

    /// Number of currently visible OS windows (excludes `Headless` and `Hibernated` surfaces).
    pub fn visible_window_count(&self) -> usize {
        self.windows
            .values()
            .filter(|w| {
                w.lifecycle != WindowLifecycleState::Closed
                    && w.presentation.is_window()
                    && w.scene_state != SceneState::Hibernated
            })
            .count()
    }

    /// Returns `true` when no managed windows or headless scenes are open.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// Borrows the ordered map of all managed windows keyed by [`SurfaceId`].
    #[inline]
    pub fn windows(&self) -> &BTreeMap<SurfaceId, ManagedWindow> {
        &self.windows
    }

    /// Returns the number of queued [`WindowLifecycleEvent`]s awaiting drain.
    #[inline]
    pub fn pending_event_count(&self) -> usize {
        self.events.len()
    }

    /// Drains and returns all queued [`WindowLifecycleEvent`]s in FIFO order.
    pub fn drain_events(&mut self) -> Vec<WindowLifecycleEvent> {
        std::mem::take(&mut self.events)
    }

    /// Drains at most `max` queued lifecycle events in FIFO order without discarding excess events.
    pub fn drain_events_up_to(&mut self, max: usize) -> Vec<WindowLifecycleEvent> {
        let n = self.events.len().min(max);
        self.events.drain(..n).collect()
    }
}
