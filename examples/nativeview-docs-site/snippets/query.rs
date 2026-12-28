//! Compiled Rust quickstart snippet included by `packages/framework/query/docs/index.mdx`.

// region: quickstart
use nativeview_query::{ManualClock, QueryClient, QueryClientConfig, QueryOptions, Shared};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, RawCall, RawReply, ReplyKind, Transport, TransportError,
};

procedures! {
    query Echo = "demo.v1.Echo/Ping" (u64) -> u64, ();
}

struct MockTransport;
impl Transport for MockTransport {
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
fn query_docs_quickstart_compiles_and_runs() {
    let client = QueryClient::with_clock(
        MockTransport,
        CborCodec::default(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let handle = client.subscribe::<Echo>(&42, QueryOptions::default()).unwrap();
    assert!(client.read::<Echo>(handle).is_pending());
    client.unsubscribe(handle);
}
// endregion: quickstart
