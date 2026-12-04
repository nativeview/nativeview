//! Per-thread `CountingAlloc` zero-allocation guard for `nve-linking` across
//! `ServiceSlots`, Direct C-ABI (`DirectLinkingClient`), and Zero-Waste Wire dispatch.

use std::hint::black_box;
use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_host_services::{ServiceError, ServiceSlotsBuilder};
use nve_linking::spec::wire::{dispatch_linking_wire, WireLinkingClient};
use nve_linking::spec::LinkingBackend as GeneratedLinkingBackend;
use nve_linking::{
    box_linking_backend_host_ops, validate_linking_url, DirectLinkingClient, LinkingBackend,
};

use nve_test_support::count_allocs;
nve_test_support::install_counting_allocator!();

struct NoAllocLinking;

impl LinkingBackend for NoAllocLinking {
    fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        validate_linking_url(url).map(drop)
    }

    fn can_open_url(&self, url: &str) -> Result<bool, ServiceError> {
        validate_linking_url(url)?;
        Ok(url.starts_with("https:"))
    }

    fn take_pending_url(&self) -> Result<Option<String>, ServiceError> {
        Ok(None)
    }
}

struct GenAdapter(Arc<NoAllocLinking>);

impl GeneratedLinkingBackend for GenAdapter {
    fn open_url(&self, url: &str) -> Result<(), NveModStatus> {
        self.0.open_url(url).map_err(NveModStatus::from)
    }
    fn can_open_url(&self, url: &str) -> Result<bool, NveModStatus> {
        self.0.can_open_url(url).map_err(NveModStatus::from)
    }
    fn take_pending_url(&self) -> Result<Option<String>, NveModStatus> {
        self.0.take_pending_url().map_err(NveModStatus::from)
    }
}

struct InlineWireTransport(GenAdapter);

impl ByteTransport for InlineWireTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        dispatch_linking_wire(&self.0, method_id, req, on_reply)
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
        .set::<dyn LinkingBackend>(backend.clone())
        .build();
    let owned_ops = box_linking_backend_host_ops(backend.clone());
    let direct = DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireLinkingClient::new(InlineWireTransport(GenAdapter(backend)));

    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<dyn LinkingBackend>().unwrap();
            assert!(svc.can_open_url(black_box("https://nve.dev/docs")).unwrap());
            svc.open_url(black_box("https://nve.dev/docs")).unwrap();
            assert_eq!(svc.take_pending_url().unwrap(), None);

            assert!(direct.can_open_url(black_box("https://nve.dev/docs")).unwrap());
            direct.open_url(black_box("https://nve.dev/docs")).unwrap();
            assert_eq!(direct.take_pending_url().unwrap(), None);

            assert!(wire.can_open_url(black_box("https://nve.dev/docs")).unwrap());
            wire.open_url(black_box("https://nve.dev/docs")).unwrap();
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
    use nve_engine::drag::DragPayloadRegistry;
    use nve_linking::{register_link_drag_contributor, Link};
    use nve_store::{ChangeSet, NodeId, NodeStore};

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
