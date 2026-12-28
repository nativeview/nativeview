//! Hardening regressions for [`nativeview_query::OptimisticTx::update_each_with_snapshot`]:
//! - Updating sibling filtered list slots when the lower-index slot is empty and metadata lives
//!   only in a higher-index sibling slot, followed by clean rollback, settlement, and opposite
//!   transition.
//! - Rebase purity across concurrent optimistic mutations, out-of-order rollback, and
//!   `patch_each_committed` committed-baseline updates.
//! - Zero-slot / pending-slot short-circuit (never calling `collect`), plus SSR lazy-hydrated
//!   `raw_response` decoding and deferred-layer folding in Phase 0.
//! - Re-entrant `collect` reads (`get_query_data`, `get_committed_query_data`, `clear`) and
//!   re-entrant `DropProbe` destruction strictly outside `CacheLock`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use nativeview_query::{
    ManualClock, MutationId, OptimisticHandle, QueryClient, QueryClientConfig, QueryHandle,
    QueryOptions, Shared,
};
use nativeview_rpc::{procedures, CallReply, CborCodec, CodecError, CodecFormat, RpcCodec, Tag64};

use super::{doc, new_client, DocErr, DummyTransport, GetDoc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum ListTab {
    #[n(0)]
    Archived,
    #[n(1)]
    Active,
    #[n(2)]
    All,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct ListItem {
    #[n(0)]
    id: u64,
    #[n(1)]
    label: String,
    #[n(2)]
    archived: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct ListPage {
    #[n(0)]
    tab: ListTab,
    #[n(1)]
    items: Vec<ListItem>,
    #[n(2)]
    active_count: u32,
    #[n(3)]
    archived_count: u32,
    #[n(4)]
    total_count: u32,
}

procedures! {
    query ListItems = "hardening.v1.ListItems/List" (ListTab) -> ListPage, DocErr,
        tags |tab, sink| {
            let id = match tab {
                ListTab::Archived => 0,
                ListTab::Active => 1,
                ListTab::All => 2,
            };
            sink.push(Tag64::keyed("list_items", id));
        };
}

#[derive(Clone, Debug)]
struct TransitionCtx {
    item: Option<ListItem>,
    target_archived: bool,
}

fn item(id: u64, label: &str, archived: bool) -> ListItem {
    ListItem {
        id,
        label: label.into(),
        archived,
    }
}

fn page(tab: ListTab, items: Vec<ListItem>, active_count: u32, archived_count: u32) -> ListPage {
    ListPage {
        tab,
        items,
        active_count,
        archived_count,
        total_count: active_count + archived_count,
    }
}

fn seed_page(
    client: &QueryClient<DummyTransport, CborCodec>,
    tab: ListTab,
    items: Vec<ListItem>,
    active_count: u32,
    archived_count: u32,
) {
    client
        .set_query_data::<ListItems>(&tab, page(tab, items, active_count, archived_count))
        .expect("seed list page");
}

fn assert_read_page(
    client: &QueryClient<DummyTransport, CborCodec>,
    handle: QueryHandle,
    tab: ListTab,
    items: Vec<ListItem>,
    active_count: u32,
    archived_count: u32,
) {
    assert_eq!(
        *client.read::<ListItems>(handle).data.expect("read list page"),
        page(tab, items, active_count, archived_count)
    );
}

fn assert_got_page(
    client: &QueryClient<DummyTransport, CborCodec>,
    tab: ListTab,
    items: Vec<ListItem>,
    active_count: u32,
    archived_count: u32,
) {
    assert_eq!(
        *client.get_query_data::<ListItems>(&tab).expect("get list page"),
        page(tab, items, active_count, archived_count)
    );
}

fn collect_transition(
    snaps: &[Shared<ListPage>],
    item_id: u64,
    target_archived: bool,
) -> TransitionCtx {
    let found = snaps
        .iter()
        .find_map(|p| p.items.iter().find(|it| it.id == item_id).cloned());
    TransitionCtx {
        item: found,
        target_archived,
    }
}

fn apply_transition(prev: &ListPage, ctx: &TransitionCtx) -> ListPage {
    let Some(ref orig) = ctx.item else {
        return prev.clone();
    };
    if orig.archived == ctx.target_archived {
        return prev.clone();
    }
    let mut updated = orig.clone();
    updated.archived = ctx.target_archived;

    let mut items: Vec<ListItem> = prev
        .items
        .iter()
        .filter(|it| it.id != orig.id)
        .cloned()
        .collect();
    let belongs_in_tab = match prev.tab {
        ListTab::All => true,
        ListTab::Active => !ctx.target_archived,
        ListTab::Archived => ctx.target_archived,
    };
    if belongs_in_tab {
        items.push(updated);
        items.sort_by_key(|it| it.id);
    }

    let (active_count, archived_count) = if ctx.target_archived {
        (
            prev.active_count.saturating_sub(1),
            prev.archived_count.saturating_add(1),
        )
    } else {
        (
            prev.active_count.saturating_add(1),
            prev.archived_count.saturating_sub(1),
        )
    };
    page(prev.tab, items, active_count, archived_count)
}

fn apply_move(
    client: &QueryClient<DummyTransport, CborCodec>,
    item_id: u64,
    target_archived: bool,
) -> OptimisticHandle {
    client.apply_optimistic(|tx| {
        tx.update_each_with_snapshot::<ListItems, _, _, _>(
            move |snaps| collect_transition(snaps, item_id, target_archived),
            apply_transition,
        );
    })
}

#[test]
fn update_each_with_snapshot_updates_lower_index_empty_sibling_rolls_back_and_reverses() {
    let client = new_client(Shared::new(ManualClock::new(1_000)));
    let opts = QueryOptions::default().stale_time_ms(60_000);

    // Slot 0 = empty `Archived` tab BEFORE Slot 1 = populated `Active` tab, and Slot 2 = `All`.
    let h_archived = client.subscribe::<ListItems>(&ListTab::Archived, opts).unwrap();
    let h_active = client.subscribe::<ListItems>(&ListTab::Active, opts).unwrap();
    let h_all = client.subscribe::<ListItems>(&ListTab::All, opts).unwrap();
    let h_doc = client.subscribe::<GetDoc>(&1, opts).unwrap();
    assert!(
        h_archived.slot.raw() < h_active.slot.raw(),
        "empty Archived slot must have lower index than Active slot"
    );

    let a_act = item(1, "Alpha", false);
    let a_arc = item(1, "Alpha", true);
    seed_page(&client, ListTab::Archived, vec![], 1, 0);
    seed_page(&client, ListTab::Active, vec![a_act.clone()], 1, 0);
    seed_page(&client, ListTab::All, vec![a_act.clone()], 1, 0);
    client.set_query_data::<GetDoc>(&1, doc(1, "untouched", 7)).unwrap();

    // 1. Active -> Archived: empty Slot 0 receives item + counts via metadata from Slot 1/2.
    let opt_err = apply_move(&client, 1, true);
    assert_eq!(opt_err.touched_count(), 3);
    assert_read_page(&client, h_archived, ListTab::Archived, vec![a_arc.clone()], 0, 1);
    assert_read_page(&client, h_active, ListTab::Active, vec![], 0, 1);
    assert_read_page(&client, h_all, ListTab::All, vec![a_arc.clone()], 0, 1);
    assert_eq!(client.read::<ListItems>(h_archived).optimistic_count, 1);
    assert_eq!(client.read::<ListItems>(h_active).optimistic_count, 1);
    assert_eq!(*client.read::<GetDoc>(h_doc).data.unwrap(), doc(1, "untouched", 7));

    // 2. Roll back on simulated server error -> every sibling slot restores cleanly.
    client.rollback_optimistic(&opt_err);
    assert_read_page(&client, h_archived, ListTab::Archived, vec![], 1, 0);
    assert_read_page(&client, h_active, ListTab::Active, vec![a_act.clone()], 1, 0);
    assert_read_page(&client, h_all, ListTab::All, vec![a_act.clone()], 1, 0);
    assert_eq!(client.read::<ListItems>(h_archived).optimistic_count, 0);
    assert_eq!(client.read::<ListItems>(h_active).optimistic_count, 0);

    // 3. Re-apply Active -> Archived, settle, and commit server refetch.
    let opt_ok = apply_move(&client, 1, true);
    let _ = client.settle_optimistic(&opt_ok);
    seed_page(&client, ListTab::Archived, vec![a_arc.clone()], 0, 1);
    seed_page(&client, ListTab::Active, vec![], 0, 1);
    seed_page(&client, ListTab::All, vec![a_arc.clone()], 0, 1);
    assert_eq!(client.read::<ListItems>(h_archived).optimistic_count, 0);
    assert_eq!(client.read::<ListItems>(h_active).optimistic_count, 0);

    // 4. Opposite transition Archived -> Active: Active is now empty and Archived holds item 1.
    let opt_rev = apply_move(&client, 1, false);
    assert_read_page(&client, h_archived, ListTab::Archived, vec![], 1, 0);
    assert_read_page(&client, h_active, ListTab::Active, vec![a_act.clone()], 1, 0);
    assert_read_page(&client, h_all, ListTab::All, vec![a_act], 1, 0);

    client.rollback_optimistic(&opt_rev);
    assert_read_page(&client, h_archived, ListTab::Archived, vec![a_arc], 0, 1);
    assert_read_page(&client, h_active, ListTab::Active, vec![], 0, 1);

    client.unsubscribe(h_archived);
    client.unsubscribe(h_active);
    client.unsubscribe(h_all);
    client.unsubscribe(h_doc);
}

#[test]
fn update_each_with_snapshot_rebase_purity_across_concurrent_rollbacks_and_committed_patches() {
    let client = new_client(Shared::new(ManualClock::new(1_000)));
    let opts = QueryOptions::default().stale_time_ms(60_000);
    let h_archived = client.subscribe::<ListItems>(&ListTab::Archived, opts).unwrap();
    let h_active = client.subscribe::<ListItems>(&ListTab::Active, opts).unwrap();

    let a_act = item(1, "Alpha", false);
    let b_act = item(2, "Beta", false);
    let c_act = item(3, "Gamma", false);
    let a_arc = item(1, "Alpha", true);
    let b_arc = item(2, "Beta", true);

    seed_page(&client, ListTab::Archived, vec![], 2, 0);
    seed_page(&client, ListTab::Active, vec![a_act.clone(), b_act.clone()], 2, 0);

    // Concurrent M1 (archive A) followed by M2 (archive B) while M1 is still in flight.
    let m1 = apply_move(&client, 1, true);
    let m2 = apply_move(&client, 2, true);
    assert_read_page(&client, h_archived, ListTab::Archived, vec![a_arc, b_arc.clone()], 0, 2);
    assert_read_page(&client, h_active, ListTab::Active, vec![], 0, 2);

    // Roll back M1 while M2 remains active: M2's immutable `Shared<TransitionCtx>` rebases purely.
    client.rollback_optimistic(&m1);
    assert_read_page(&client, h_archived, ListTab::Archived, vec![b_arc.clone()], 1, 1);
    assert_read_page(&client, h_active, ListTab::Active, vec![a_act.clone()], 1, 1);
    assert_eq!(client.read::<ListItems>(h_archived).optimistic_count, 1);

    // Server push via `patch_each_committed` adds item C (active) while M2 is active -> M2 rebases.
    let patched = client.patch_each_committed::<ListItems>(|p| {
        let mut items = p.items.clone();
        if p.tab == ListTab::Active {
            items.push(c_act.clone());
        }
        Some(page(p.tab, items, p.active_count + 1, p.archived_count))
    });
    assert_eq!(patched, 2);
    assert_read_page(&client, h_archived, ListTab::Archived, vec![b_arc], 2, 1);
    assert_read_page(&client, h_active, ListTab::Active, vec![a_act.clone(), c_act.clone()], 2, 1);

    // Rolling back M2 reveals the patched committed baseline cleanly.
    client.rollback_optimistic(&m2);
    assert_read_page(&client, h_archived, ListTab::Archived, vec![], 3, 0);
    assert_read_page(&client, h_active, ListTab::Active, vec![a_act, b_act, c_act], 3, 0);

    client.unsubscribe(h_archived);
    client.unsubscribe(h_active);
}

#[test]
fn update_each_with_snapshot_skips_collect_on_zero_slots_and_decodes_ssr_lazy_hydration() {
    let clock = Shared::new(ManualClock::new(1_000));
    let empty_client = new_client(Shared::clone(&clock));

    // 1. Zero slots & pending data-less slot: `collect` must NOT run.
    let collect_calls = Arc::new(AtomicUsize::new(0));
    for with_pending_sub in [false, true] {
        let sub = with_pending_sub.then(|| {
            empty_client
                .subscribe::<ListItems>(&ListTab::Active, QueryOptions::default())
                .unwrap()
        });
        let calls = Arc::clone(&collect_calls);
        let h = empty_client.apply_optimistic(move |tx| {
            tx.update_each_with_snapshot::<ListItems, _, _, _>(
                move |snaps| {
                    calls.fetch_add(1, Ordering::Relaxed);
                    collect_transition(snaps, 1, true)
                },
                apply_transition,
            );
        });
        assert_eq!(collect_calls.load(Ordering::Relaxed), 0);
        assert_eq!(h.touched_count(), 0);
        assert_eq!(h.mutation_id(), MutationId(0));
        if let Some(s) = sub {
            empty_client.unsubscribe(s);
        }
    }

    // 2. SSR lazy-hydrated slots: decode ONLY Archived (empty), leave Active lazy-hydrated.
    let src = new_client(Shared::clone(&clock));
    let a_act = item(1, "HydratedAlpha", false);
    let a_arc = item(1, "HydratedAlpha", true);
    seed_page(&src, ListTab::Archived, vec![], 1, 0);
    seed_page(&src, ListTab::Active, vec![a_act.clone()], 1, 0);
    let blob = src.dehydrate_bytes().unwrap();

    let hydrated = new_client(clock);
    assert_eq!(hydrated.hydrate_bytes(&blob).unwrap(), 2);
    assert_got_page(&hydrated, ListTab::Archived, vec![], 1, 0);

    // M1 discovers item 1 by decoding lazy Active outside lock; M2 stacks BEFORE Active is read,
    // verifying Phase 0 folds deferred layers onto lazy-hydrated raw bytes!
    let m1 = apply_move(&hydrated, 1, true);
    assert_eq!(m1.touched_count(), 2);
    assert_got_page(&hydrated, ListTab::Archived, vec![a_arc.clone()], 0, 1);

    let m2 = apply_move(&hydrated, 1, false);
    assert_got_page(&hydrated, ListTab::Archived, vec![], 1, 0);
    assert_got_page(&hydrated, ListTab::Active, vec![a_act.clone()], 1, 0);

    hydrated.rollback_optimistic(&m2);
    assert_got_page(&hydrated, ListTab::Archived, vec![a_arc], 0, 1);
    assert_got_page(&hydrated, ListTab::Active, vec![], 0, 1);
    hydrated.rollback_optimistic(&m1);
    assert_got_page(&hydrated, ListTab::Active, vec![a_act], 1, 0);
}

#[test]
fn update_each_with_snapshot_reentrant_collect_and_drop_probe_never_hold_cache_lock() {
    #[derive(Clone, Default)]
    struct ProbeCodec;

    impl CodecFormat for ProbeCodec {
        const CONTENT_TYPE: &'static str = "application/x-snapshot-probe";
    }

    impl RpcCodec<u64> for ProbeCodec {
        fn encode_into(&self, value: &u64, buf: &mut Vec<u8>) -> Result<(), CodecError> {
            buf.extend_from_slice(&value.to_le_bytes());
            Ok(())
        }
        fn decode_bounded(&self, bytes: &[u8]) -> Result<u64, CodecError> {
            let arr: [u8; 8] = bytes
                .try_into()
                .map_err(|_| CodecError::Decode("bad u64".into()))?;
            Ok(u64::from_le_bytes(arr))
        }
    }

    struct DropProbe {
        key: u64,
        val: u32,
        client: QueryClient<DummyTransport, ProbeCodec>,
        reentries: Arc<AtomicUsize>,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            let _ = self.client.get_query_data::<GetSnapProbe>(&self.key);
            let _ = self.client.get_committed_query_data::<GetSnapProbe>(&self.key);
            let _ = self.client.live_slot_count();
            self.reentries.fetch_add(1, Ordering::Relaxed);
        }
    }

    impl RpcCodec<DropProbe> for ProbeCodec {
        fn encode_into(&self, value: &DropProbe, buf: &mut Vec<u8>) -> Result<(), CodecError> {
            buf.extend_from_slice(&value.val.to_le_bytes());
            Ok(())
        }
        fn decode_bounded(&self, _bytes: &[u8]) -> Result<DropProbe, CodecError> {
            Err(CodecError::Decode("unused".into()))
        }
    }

    struct ProbeCtx {
        sum: u32,
        _guard: DropProbe,
    }

    procedures! {
        query GetSnapProbe = "hardening.v1.SnapProbes/Get" (u64) -> DropProbe, DocErr;
    }

    let client = QueryClient::with_clock(
        DummyTransport,
        ProbeCodec,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let reentries = Arc::new(AtomicUsize::new(0));
    let mk = |key: u64, val: u32| DropProbe {
        key,
        val,
        client: client.clone(),
        reentries: Arc::clone(&reentries),
    };
    let next_probe = |prev: &DropProbe, delta: u32| DropProbe {
        key: prev.key,
        val: prev.val + delta,
        client: prev.client.clone(),
        reentries: Arc::clone(&prev.reentries),
    };

    // 1. Zero-slots path drops `DropProbe` captured in both `collect` and `transform` outside lock.
    let (p_col_empty, p_tr_empty) = (mk(1, 0), mk(2, 0));
    let h_zero = client.apply_optimistic(move |tx| {
        tx.update_each_with_snapshot::<GetSnapProbe, _, _, _>(
            move |_| ProbeCtx { sum: 0, _guard: p_col_empty },
            move |prev, _| {
                let _keep = &p_tr_empty;
                next_probe(prev, 0)
            },
        );
    });
    assert_eq!(h_zero.touched_count(), 0);

    // 2. Populated path: `collect` re-enters `get_query_data` + `live_slot_count`, then rollback
    //    and settle drop every `DropProbe` strictly outside `CacheLock`.
    let h1 = client.subscribe::<GetSnapProbe>(&1, QueryOptions::default()).unwrap();
    client.set_query_data::<GetSnapProbe>(&1, mk(1, 10)).unwrap();
    client.set_query_data::<GetSnapProbe>(&2, mk(2, 20)).unwrap();

    let (c_reenter, r_ctx, p_col, p_tr) = (
        client.clone(),
        Arc::clone(&reentries),
        mk(1, 100),
        mk(2, 200),
    );
    let opt = client.apply_optimistic(move |tx| {
        tx.update_each_with_snapshot::<GetSnapProbe, _, _, _>(
            move |snaps| {
                let _keep = &p_col;
                assert_eq!(c_reenter.get_query_data::<GetSnapProbe>(&1).unwrap().val, 10);
                assert_eq!(
                    c_reenter.get_committed_query_data::<GetSnapProbe>(&2).unwrap().val,
                    20
                );
                assert_eq!(c_reenter.live_slot_count(), 2);
                let sum: u32 = snaps.iter().map(|s| s.val).sum();
                ProbeCtx {
                    sum,
                    _guard: DropProbe { key: 1, val: sum, client: c_reenter, reentries: r_ctx },
                }
            },
            move |prev, ctx| {
                let _keep = &p_tr;
                next_probe(prev, ctx.sum)
            },
        );
    });
    assert_eq!(opt.touched_count(), 2);
    assert_eq!(client.get_query_data::<GetSnapProbe>(&1).unwrap().val, 40);
    assert_eq!(client.get_query_data::<GetSnapProbe>(&2).unwrap().val, 50);

    client.rollback_optimistic(&opt);
    assert_eq!(client.get_query_data::<GetSnapProbe>(&1).unwrap().val, 10);
    assert_eq!(client.get_query_data::<GetSnapProbe>(&2).unwrap().val, 20);

    // 3. Settle + `complete_fetch` retires layer and drops `ProbeCtx` strictly outside `CacheLock`.
    let (c_settle, r_settle) = (client.clone(), Arc::clone(&reentries));
    let opt_settle = client.apply_optimistic(move |tx| {
        tx.update_each_with_snapshot::<GetSnapProbe, _, _, _>(
            move |snaps| ProbeCtx {
                sum: snaps.iter().map(|s| s.val).sum(),
                _guard: DropProbe { key: 1, val: 0, client: c_settle, reentries: r_settle },
            },
            move |prev, ctx| next_probe(prev, ctx.sum),
        );
    });
    let _ = client.settle_optimistic(&opt_settle);
    let (ticket, _) = client.begin_fetch_for::<GetSnapProbe>(h1).unwrap();
    assert!(client.complete_fetch::<GetSnapProbe>(
        ticket,
        Ok(CallReply {
            value: mk(1, 99),
            raw_body: Bytes::copy_from_slice(&99u32.to_le_bytes()),
            invalidated_tags: Vec::new(),
            invalidate_all: false,
        }),
    ));
    client.unsubscribe(h1);

    // 4. `clear()` inside `collect`: Phase 1 finds 0 live slots and drops resolved `ProbeCtx` outside lock.
    let (c_clear, r_clear) = (client.clone(), Arc::clone(&reentries));
    let h_cleared = client.apply_optimistic(move |tx| {
        tx.update_each_with_snapshot::<GetSnapProbe, _, _, _>(
            move |_| {
                c_clear.clear();
                ProbeCtx {
                    sum: 1,
                    _guard: DropProbe { key: 1, val: 0, client: c_clear, reentries: r_clear },
                }
            },
            move |prev, ctx| next_probe(prev, ctx.sum),
        );
    });
    assert_eq!(h_cleared.touched_count(), 0);
    assert!(
        reentries.load(Ordering::Relaxed) >= 8,
        "DropProbe must have re-entered CacheLock across empty, rollback, settle, and cleared paths"
    );
}
