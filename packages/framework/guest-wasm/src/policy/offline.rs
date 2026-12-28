//! A WebAssembly target cannot own native listeners. Never forward a guest URL directly.
use super::{OriginPolicyProxy, PostReplyAction};
use nativeview_abi::NvModStatus;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingRoute {}

#[derive(Default)]
pub(super) struct Sessions;
impl Sessions {
    pub(super) fn clear(&self) {}
    pub(super) fn owns(&self, _: u32, _: u32) -> bool {
        false
    }
    pub(super) fn close(&self, _: u32, _: u32) {}
    pub(super) fn finish(&self, _: &PendingRoute, _: bool, _: &[u8]) {}
}

impl OriginPolicyProxy {
    pub(super) fn browser_route(&self) -> Result<(String, PostReplyAction), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub(super) fn empty_video_route(&self) -> Result<PostReplyAction, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub(super) fn video_route(
        &self,
        _: &str,
        _: Option<u32>,
    ) -> Result<(String, PostReplyAction), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
}
