//! Edge-case TDD tests for shared-slot mixed enabled/disabled refcounts, disabled queries across
//! `QueryClient::clear()`, imperative `refetch()` while disabled, and non-panicking codec bind
//! error surfacing.

use core::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_query::{
    InfinitePage, InfiniteQueryOptions, ManualClock, QueryClientConfig, QueryOptions, Shared,
};
use nativeview_query_view::prelude::*;
use nativeview_reactive::Signal;
use nativeview_rpc::{
    procedures, BoxFuture, RawCall, RawReply, ReplyKind, RpcError, Tag64, Transport,
    TransportError,
};
use nativeview_view::{ReactiveSurface, Show, Text};

use super::common::{pump_settled, ControlledTransport, GetItem};

#[derive(Clone, Debug, PartialEq, Eq)]
struct FallibleArgs {
    fail: bool,
    value: u64,
}

impl<C> minicbor::Encode<C> for FallibleArgs {
    fn encode<W: minicbor::encode::Write>(
        &self,
        e: &mut minicbor::Encoder<W>,
        _ctx: &mut C,
    ) -> Result<(), minicbor::encode::Error<W::Error>> {
        if self.fail {
            return Err(minicbor::encode::Error::message("synthetic encode failure"));
        }
        e.u64(self.value)?;
        Ok(())
    }
}

impl<'b, C> minicbor::Decode<'b, C> for FallibleArgs {
    fn decode(
        d: &mut minicbor::Decoder<'b>,
        _ctx: &mut C,
    ) -> Result<Self, minicbor::decode::Error> {
        Ok(Self {
            fail: false,
            value: d.u64()?,
        })
    }
}

procedures! {
    query FallibleQuery = "edge.v1.Test/Fallible" (FallibleArgs) -> u64, ();
}

#[derive(Clone, Default)]
struct EchoU64Transport;

impl Transport for EchoU64Transport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        Box::pin(async move {
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body: req.body,
            })
        })
    }
}

#[test]
fn shared_slot_mixed_enabled_disabled_hooks_keep_client_refcount_exact() {
    let transport = ControlledTransport::new(false);
    let clock = Shared::new(ManualClock::new(1_000));
    let client = erased_query_client_with_clock(
        transport,
        clock.clone(),
        QueryClientConfig::default(),
    );

    let show_b_box: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let qa_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let qb_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let sb = Rc::clone(&show_b_box);
    let qab = Rc::clone(&qa_box);
    let qbb = Rc::clone(&qb_box);
    let client_mount = client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let show_b = Signal::new(true);
            *sb.borrow_mut() = Some(show_b);
            let qa = use_query_with::<GetItem>(
                1,
                QueryOptions::default().stale_time_ms(0).enabled(true),
            );
            *qab.borrow_mut() = Some(qa);
            Show::new(show_b, move || {
                let qb = use_query_with::<GetItem>(
                    1,
                    QueryOptions::default().stale_time_ms(0).enabled(false),
                );
                *qbb.borrow_mut() = Some(qb);
                Text("B")
            })
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let qa = qa_box.borrow().unwrap();
    let qb = qb_box.borrow().unwrap();
    let show_b = show_b_box.borrow().unwrap();

    // `qa` enabled + `qb` disabled -> slot is enabled (refcount 1), focus/reconnect/invalidate include it.
    assert_eq!(client.on_window_focus().len(), 1);
    assert_eq!(client.on_network_online().len(), 1);
    assert_eq!(client.invalidate_tags(&[Tag64::keyed("item", 1)]).len(), 1);

    // Disabling `qa` drops enabled refcount 1 -> 0 -> focus/reconnect/invalidate ALL exclude it!
    surface.run_in_runtime(|| qa.set_enabled(false));
    pump_settled(&mut surface, &mut frame);
    assert!(client.on_window_focus().is_empty());
    assert!(client.on_network_online().is_empty());
    assert!(client.invalidate_tags(&[Tag64::keyed("item", 1)]).is_empty());
    assert!(client.invalidate_all().is_empty());

    // Enabling `qb` brings refcount 0 -> 1 -> focus/reconnect/invalidate include it again!
    surface.run_in_runtime(|| qb.set_enabled(true));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(client.on_window_focus().len(), 1);
    assert_eq!(client.on_network_online().len(), 1);

    // Unmounting enabled `qb` while disabled `qa` stays drops refcount 1 -> 0!
    surface.run_in_runtime(|| show_b.set(false));
    pump_settled(&mut surface, &mut frame);
    assert!(client.on_window_focus().is_empty());
    assert!(client.on_network_online().is_empty());
    assert!(client.invalidate_all().is_empty());
}

#[test]
fn imperative_refetch_works_while_disabled_and_disabled_hooks_stay_idle_after_clear() {
    let transport = ControlledTransport::new(false);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );

    let q_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let iq_box: Rc<RefCell<Option<UseInfiniteQuery<GetItem, u64, u64>>>> =
        Rc::new(RefCell::new(None));
    let qb = Rc::clone(&q_box);
    let iqb = Rc::clone(&iq_box);
    let client_mount = client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let q = use_query_with::<GetItem>(7, QueryOptions::default().enabled(false));
            let iq = use_infinite_query_with::<GetItem, u64, u64>(
                InfiniteQueryOptions::default().enabled(false),
                None,
                |cur| cur.unwrap_or(7),
                |it| InfinitePage::new(Some(it.id), vec![it.id], None),
            );
            *qb.borrow_mut() = Some(q);
            *iqb.borrow_mut() = Some(iq);
            Text("DISABLED")
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let q = q_box.borrow().unwrap();
    let iq = iq_box.borrow().unwrap();
    assert_eq!(transport.call_count(), 0);

    // Imperative refetch() works even when enabled == false, without flipping is_enabled()!
    surface.run_in_runtime(|| q.refetch());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);
    assert_eq!(surface.run_in_runtime(|| q.data().unwrap().id), 7);
    assert!(surface.run_in_runtime(|| !q.is_enabled()));

    // Tag invalidation while disabled triggers 0 auto-refetches.
    assert!(client.invalidate_tags(&[Tag64::keyed("item", 7)]).is_empty());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);

    // Calling client.clear() while both hooks are disabled wipes data with 0 auto-refetches!
    client.clear();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);
    assert!(surface.run_in_runtime(|| q.data().is_none()));
    assert_eq!(surface.run_in_runtime(|| iq.page_count()), 0);
}

#[test]
fn codec_encode_error_surfaces_in_snapshot_and_suspend_without_panicking() {
    let client = erased_query_client_with_clock(
        EchoU64Transport,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );

    let q_box: Rc<RefCell<Option<UseQuery<FallibleQuery>>>> = Rc::new(RefCell::new(None));
    let qb = Rc::clone(&q_box);
    let client_mount = client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let q = use_query_with::<FallibleQuery>(
                FallibleArgs {
                    fail: true,
                    value: 1,
                },
                QueryOptions::default(),
            );
            *qb.borrow_mut() = Some(q);
            Text("CODEC_ERR")
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let q = q_box.borrow().unwrap();

    // Codec encode error surfaces cleanly instead of panicking or silently going blank.
    let err = surface.run_in_runtime(|| q.error()).expect("codec error");
    assert!(matches!(err.as_ref(), RpcError::Codec(_)));
    assert!(matches!(
        surface.run_in_runtime(|| q.suspend_result()),
        Some(Err(e)) if matches!(e.as_ref(), RpcError::Codec(_))
    ));

    // Rebinding to valid arguments clears bind_error and fetches cleanly!
    surface.run_in_runtime(|| {
        q.rebind(
            FallibleArgs {
                fail: false,
                value: 42,
            },
            QueryOptions::default(),
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| q.error().is_none()));
    assert_eq!(surface.run_in_runtime(|| *q.data().unwrap()), 42);
}
