//! Per-thread `CountingAlloc` zero-allocation guard for `nativeview-linking` across
//! `ServiceSlots`, Direct C-ABI (`DirectLinkingClient`), and Zero-Waste Wire dispatch.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_linking::spec::wire::{dispatch_linking_wire, WireLinkingClient};
use nativeview_linking::{
    box_linking_host_ops, AppClipOverlayPosition, DirectLinkingClient, LinkingBackend,
    LinkingService,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

struct NoAllocLinking;

impl LinkingBackend for NoAllocLinking {
    fn open_url(&self, _url: &str) -> Result<(), NvModStatus> {
        Ok(())
    }

    fn can_open_url(&self, url: &str) -> Result<bool, NvModStatus> {
        Ok(url.starts_with("https:"))
    }

    fn take_pending_url(&self) -> Result<Option<String>, NvModStatus> {
        Ok(None)
    }

    fn is_app_clip(&self) -> Result<bool, NvModStatus> {
        Ok(false)
    }

    fn present_app_clip_overlay(&self, _position: AppClipOverlayPosition) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn dismiss_app_clip_overlay(&self) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
}

struct InlineWireTransport(Arc<NoAllocLinking>);

impl ByteTransport for InlineWireTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        dispatch_linking_wire(&*self.0, method_id, req, on_reply)
    }

    fn call_async(
        &self,
        _service_id: u32,
        _method_id: u32,
        _req: &[u8],
        on_done: TransportDoneFn,
    ) {
        on_done(Err(TransportError::Unsupported));
    }
}

#[test]
fn linking_service_slots_direct_c_abi_and_wire_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let backend = Arc::new(NoAllocLinking);
    let slots = ServiceSlotsBuilder::new()
        .set_value(LinkingService::new(backend.clone()))
        .build();
    let owned_ops = box_linking_host_ops(backend.clone());
    let direct = DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireLinkingClient::new(InlineWireTransport(backend));

    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<LinkingService>().unwrap();
            assert!(svc.can_open_url(black_box("https://nv.dev/docs")).unwrap());
            svc.open_url(black_box("https://nv.dev/docs")).unwrap();
            assert_eq!(svc.take_pending_url().unwrap(), None);

            assert!(direct.can_open_url(black_box("https://nv.dev/docs")).unwrap());
            direct.open_url(black_box("https://nv.dev/docs")).unwrap();
            assert_eq!(direct.take_pending_url().unwrap(), None);

            assert!(wire.can_open_url(black_box("https://nv.dev/docs")).unwrap());
            wire.open_url(black_box("https://nv.dev/docs")).unwrap();
            assert_eq!(wire.take_pending_url().unwrap(), None);
        }
    });
    assert_eq!(
        allocs, 0,
        "linking steady-state ServiceSlots/Direct/Wire dispatch must do 0 heap allocations"
    );
}

#[test]
fn link_drag_contributor_is_zero_alloc_on_non_link_and_empty_href() {
    use nativeview_engine::drag::DragPayloadRegistry;
    use nativeview_linking::{register_link_drag_contributor, Link};
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (plain, empty_link) = {
        let mut tx = store.tx();
        let plain = tx.create();
        let empty_link = tx.create();
        tx.edit::<Link>(empty_link).href("");
        tx.set_children(NodeId::ROOT, &[plain, empty_link]);
        tx.commit_into(&mut changes);
        (plain, empty_link)
    };
    let mut reg = DragPayloadRegistry::new();
    register_link_drag_contributor(&mut reg);

    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            assert_eq!(reg.contribute(&store, black_box(plain)), None);
            assert_eq!(reg.contribute(&store, black_box(empty_link)), None);
        }
    });
    assert_eq!(
        allocs, 0,
        "LinkDragContributor must allocate 0 times for non-link / empty-href nodes"
    );
}
