//! Stateful Direct-First [`TvHybrid`](crate::spec::TvHybrid) engine delegating directly to
//! [`crate::SpatialFocusEngine`], [`crate::GamepadRepeater`], [`crate::TvOverscanInsets`], and
//! [`crate::map_web_tv_key`].

use nativeview_store::NodeId;

use crate::spec::{
    FocusDirection as WireFocusDirection, FocusOutcome as WireFocusOutcome,
    GamepadFrame as WireGamepadFrame, RemoteAction as WireRemoteAction,
    RemoteInput as WireRemoteInput, ScrollAdjustment as WireScrollAdjustment,
    ScrollRegion as WireScrollRegion, SpatialFocusNode as WireSpatialFocusNode,
    SpatialRect as WireSpatialRect, TextInputContext as WireTextInputContext,
    TvHybrid, TvOverscanInsets as WireTvOverscanInsets, WebKeyInput as WireWebKeyInput,
    WebTvPlatform as WireWebTvPlatform,
};
use crate::{
    map_web_tv_key, FocusDirection, FocusOutcome, GamepadFrame, GamepadRepeater, RemoteAction,
    RemoteInput, RemoteTimestampUs, ScrollAdjustment, ScrollRegion, SpatialFocusEngine,
    SpatialFocusGroupId, SpatialFocusNode, SpatialRect, TextInputContext, TvOverscanInsets,
    WebKeyInput, WebTvPlatform,
};

#[inline]
const fn from_wire_dir(dir: WireFocusDirection) -> FocusDirection {
    match dir {
        WireFocusDirection::Up => FocusDirection::Up,
        WireFocusDirection::Down => FocusDirection::Down,
        WireFocusDirection::Left => FocusDirection::Left,
        WireFocusDirection::Right => FocusDirection::Right,
    }
}

#[inline]
const fn from_wire_action(action: WireRemoteAction) -> Option<RemoteAction> {
    RemoteAction::from_code(action as u8)
}

#[inline]
const fn to_wire_action(action: RemoteAction) -> Option<WireRemoteAction> {
    WireRemoteAction::try_from_u32(action.code() as u32)
}

#[inline]
const fn from_wire_platform(platform: WireWebTvPlatform) -> WebTvPlatform {
    match platform {
        WireWebTvPlatform::Standard => WebTvPlatform::Standard,
        WireWebTvPlatform::Tizen => WebTvPlatform::Tizen,
        WireWebTvPlatform::WebOs => WebTvPlatform::WebOs,
        WireWebTvPlatform::AndroidTv => WebTvPlatform::AndroidTv,
        WireWebTvPlatform::Xbox => WebTvPlatform::Xbox,
        WireWebTvPlatform::PlayStation => WebTvPlatform::PlayStation,
    }
}

#[inline]
const fn to_wire_platform(platform: WebTvPlatform) -> WireWebTvPlatform {
    match platform {
        WebTvPlatform::Standard => WireWebTvPlatform::Standard,
        WebTvPlatform::Tizen => WireWebTvPlatform::Tizen,
        WebTvPlatform::WebOs => WireWebTvPlatform::WebOs,
        WebTvPlatform::AndroidTv => WireWebTvPlatform::AndroidTv,
        WebTvPlatform::Xbox => WireWebTvPlatform::Xbox,
        WebTvPlatform::PlayStation => WireWebTvPlatform::PlayStation,
    }
}

#[inline]
const fn from_wire_text_ctx(ctx: WireTextInputContext) -> TextInputContext {
    match ctx {
        WireTextInputContext::None => TextInputContext::None,
        WireTextInputContext::SingleLine => TextInputContext::SingleLine,
        WireTextInputContext::MultiLine => TextInputContext::MultiLine,
    }
}

#[inline]
const fn from_wire_rect(r: WireSpatialRect) -> SpatialRect {
    SpatialRect::new(r.x, r.y, r.width, r.height)
}

#[inline]
const fn to_wire_rect(r: SpatialRect) -> WireSpatialRect {
    WireSpatialRect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

#[inline]
const fn raw_to_node_id(raw: u32) -> NodeId {
    match NodeId::from_raw(raw) {
        Some(id) => id,
        None => NodeId::NULL,
    }
}

#[inline]
fn from_wire_node(n: WireSpatialFocusNode) -> SpatialFocusNode {
    SpatialFocusNode {
        id: raw_to_node_id(n.id),
        rect: from_wire_rect(n.rect),
        group: (n.group_id != 0).then_some(SpatialFocusGroupId(n.group_id)),
        disabled: n.disabled,
        traps_focus: n.traps_focus,
        next: [
            raw_to_node_id(n.next_up),
            raw_to_node_id(n.next_down),
            raw_to_node_id(n.next_left),
            raw_to_node_id(n.next_right),
        ],
    }
}

#[inline]
const fn from_wire_scroll_region(r: WireScrollRegion) -> ScrollRegion {
    ScrollRegion {
        viewport_origin_x: r.viewport_origin_x,
        viewport_origin_y: r.viewport_origin_y,
        viewport_width: r.viewport_width,
        viewport_height: r.viewport_height,
        content_width: r.content_width,
        content_height: r.content_height,
        margin_px: r.margin_px,
    }
}

#[inline]
const fn to_wire_scroll_adj(a: ScrollAdjustment) -> WireScrollAdjustment {
    WireScrollAdjustment {
        target_offset_x: a.target_offset_x,
        target_offset_y: a.target_offset_y,
        changed: a.changed,
    }
}

#[inline]
const fn from_wire_overscan(i: WireTvOverscanInsets) -> TvOverscanInsets {
    TvOverscanInsets {
        top: i.top,
        right: i.right,
        bottom: i.bottom,
        left: i.left,
    }
}

#[inline]
const fn to_wire_overscan(i: TvOverscanInsets) -> WireTvOverscanInsets {
    WireTvOverscanInsets {
        top: i.top,
        right: i.right,
        bottom: i.bottom,
        left: i.left,
    }
}

/// Stateful Direct-FFI engine backing [`TvHybrid`] with a [`SpatialFocusEngine`] and
/// [`GamepadRepeater`].
#[derive(Debug, Default, Clone)]
pub struct DirectTvEngine {
    focus: SpatialFocusEngine,
    gamepad: GamepadRepeater,
}

impl DirectTvEngine {
    /// Creates an empty [`DirectTvEngine`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Borrows the underlying [`SpatialFocusEngine`].
    #[must_use]
    pub fn focus(&self) -> &SpatialFocusEngine {
        &self.focus
    }

    /// Mutably borrows the underlying [`SpatialFocusEngine`].
    pub fn focus_mut(&mut self) -> &mut SpatialFocusEngine {
        &mut self.focus
    }
}

impl TvHybrid for DirectTvEngine {
    #[inline]
    fn set_wrap_axis(&mut self, wrap: bool) {
        self.focus.set_wrap_axis(wrap);
    }

    #[inline]
    fn wrap_axis(&mut self) -> bool {
        self.focus.wrap_axis()
    }

    #[inline]
    fn set_viewport(&mut self, viewport: Option<WireSpatialRect>) {
        self.focus.set_viewport(viewport.map(from_wire_rect));
    }

    fn register_nodes(&mut self, nodes: Vec<WireSpatialFocusNode>) {
        self.focus
            .register_all(nodes.into_iter().map(from_wire_node));
    }

    fn replace_nodes(&mut self, nodes: Vec<WireSpatialFocusNode>) {
        self.focus
            .replace_nodes(nodes.into_iter().map(from_wire_node));
    }

    #[inline]
    fn unregister_node(&mut self, id: u32) -> bool {
        NodeId::from_raw(id).is_some_and(|nid| self.focus.unregister(nid).is_some())
    }

    #[inline]
    fn clear(&mut self) {
        self.focus.clear();
        self.gamepad.reset();
    }

    #[inline]
    fn focused(&mut self) -> Option<u32> {
        self.focus.focused().map(NodeId::raw)
    }

    #[inline]
    fn set_focus(&mut self, id: u32) -> bool {
        NodeId::from_raw(id).is_some_and(|nid| self.focus.set_focus(nid))
    }

    #[inline]
    fn clear_focus(&mut self) {
        self.focus.clear_focus();
    }

    #[inline]
    fn move_focus(&mut self, direction: WireFocusDirection) -> Option<u32> {
        self.focus
            .move_focus(from_wire_dir(direction))
            .map(NodeId::raw)
    }

    #[inline]
    fn handle_input(&mut self, input: WireRemoteInput) -> WireFocusOutcome {
        let Some(action) = from_wire_action(input.action) else {
            return WireFocusOutcome::Blocked;
        };
        let outcome = self.focus.handle_input(RemoteInput {
            action,
            repeat: input.repeat,
            timestamp_us: RemoteTimestampUs::new(input.timestamp_us),
        });
        match outcome {
            FocusOutcome::Moved(nid) => WireFocusOutcome::Moved(nid.raw()),
            FocusOutcome::Blocked => WireFocusOutcome::Blocked,
            FocusOutcome::Throttled => WireFocusOutcome::Throttled,
            FocusOutcome::Action(act) => to_wire_action(act)
                .map_or(WireFocusOutcome::Blocked, WireFocusOutcome::Action),
        }
    }

    #[inline]
    fn last_focused_in_group(&mut self, group_id: u32) -> Option<u32> {
        if group_id == 0 {
            return None;
        }
        self.focus
            .last_focused_in_group(SpatialFocusGroupId(group_id))
            .map(NodeId::raw)
    }

    #[inline]
    fn compute_scroll_into_view(
        &mut self,
        node_id: u32,
        region: WireScrollRegion,
    ) -> Option<WireScrollAdjustment> {
        let nid = NodeId::from_raw(node_id)?;
        self.focus
            .compute_scroll_into_view(nid, from_wire_scroll_region(region))
            .map(to_wire_scroll_adj)
    }

    #[inline]
    fn overscan_for_viewport(
        &mut self,
        width: f32,
        height: f32,
        ratio: f32,
    ) -> WireTvOverscanInsets {
        to_wire_overscan(TvOverscanInsets::for_viewport(width, height, ratio))
    }

    #[inline]
    fn overscan_safe_rect(
        &mut self,
        insets: WireTvOverscanInsets,
        width: f32,
        height: f32,
    ) -> WireSpatialRect {
        to_wire_rect(from_wire_overscan(insets).safe_rect(width, height))
    }

    #[inline]
    fn detect_web_tv_platform(&mut self, user_agent: &str) -> WireWebTvPlatform {
        to_wire_platform(WebTvPlatform::from_user_agent(user_agent))
    }

    #[inline]
    fn map_web_tv_key(
        &mut self,
        platform: WireWebTvPlatform,
        input: WireWebKeyInput,
    ) -> Option<WireRemoteAction> {
        let borrowed = WebKeyInput {
            key: input.key.as_str(),
            code: input.code.as_str(),
            key_code: input.key_code,
            is_composing: input.is_composing,
            command_modifier: input.command_modifier,
            text_input: from_wire_text_ctx(input.text_input),
        };
        map_web_tv_key(from_wire_platform(platform), &borrowed).and_then(to_wire_action)
    }

    fn poll_gamepad(&mut self, frame: WireGamepadFrame, now_us: u64) -> Vec<WireRemoteInput> {
        let mut out = Vec::new();
        self.gamepad.update(
            GamepadFrame {
                pressed: frame.pressed,
                axis_x: frame.axis_x,
                axis_y: frame.axis_y,
            },
            now_us,
            |ev| {
                if let Some(action) = to_wire_action(ev.action) {
                    out.push(WireRemoteInput {
                        action,
                        timestamp_us: ev.timestamp_us.as_u64(),
                        repeat: ev.repeat,
                    });
                }
            },
        );
        out
    }

    #[inline]
    fn reset_gamepad(&mut self) {
        self.gamepad.reset();
    }
}
