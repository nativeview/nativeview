//! Integration, edge-case, race-condition, and `CountingAlloc` tests for offline query
//! persistence (`NVQP` v1) and multi-tab cache synchronization (`NVQB` v1).

use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_query::persist::{
    buster_hash, decode_persist_envelope, encode_persist_envelope, MemoryPersister, PersistConfig,
    PersistError, QueryPersister, MAX_PERSIST_ENVELOPE_BYTES, MAX_PERSIST_PAYLOAD_BYTES,
    NVQP_MAGIC, NVQP_VERSION,
};
use nativeview_query::sync::{
    decode_sync_packet, encode_sync_packet, with_encoded_sync_packet, MemoryBroadcastBus,
    QuerySyncBridge, SyncError, SyncMessage, SyncMessageRef, MAX_SYNC_ARGS_BYTES,
    MAX_SYNC_FUTURE_SKEW_MS, MAX_SYNC_TAGS, NVQB_MAGIC, NVQB_VERSION,
};
use nativeview_query::{
    DehydrateCursor, DehydrateError, ManualClock, QueryClient, QueryClientConfig, QueryOptions,
    Shared,
};
use nativeview_rpc::{CborCodec, Procedure, RpcError, RpcStatus, Tag64};

use crate::{block_on, DemoErr, GetItem, Item, ListItems, RenameInput, RenameItem, ScriptedTransport};

fn make_client(
    clock: Shared<ManualClock>,
    transport: ScriptedTransport,
) -> QueryClient<ScriptedTransport, CborCodec> {
    QueryClient::with_clock(
        transport,
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    )
}

#[derive(Clone)]
struct DomainErrTransport {
    body: bytes::Bytes,
}

impl nativeview_rpc::Transport for DomainErrTransport {
    fn call_raw<'a>(
        &'a self,
        _req: nativeview_rpc::RawCall,
    ) -> nativeview_rpc::BoxFuture<'a, Result<nativeview_rpc::RawReply, nativeview_rpc::TransportError>>
    {
        let body = self.body.clone();
        Box::pin(async move {
            Ok(nativeview_rpc::RawReply {
                http_status: 422,
                kind: nativeview_rpc::ReplyKind::Domain,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body,
            })
        })
    }
}


mod limits_and_alloc;
mod multi_tab;
mod offline_and_file;
