//! Executor contract, body-timeout edge cases, outgoing failure-injection, and positive WASI
//! invariant probe tests for `nativeview-http-wasip2`.

#![cfg(not(target_arch = "wasm32"))]

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};
use core::time::Duration;

use http::Method;
use nativeview_http_wasip2::testing::{MockClock, MockExchangeReport, MockReadStep, MockWasiExchange};
use nativeview_http_wasip2::{
    block_on, block_on_with_self_wake_limit, handle_exchange, handle_exchange_async,
    wait_either_pollable, wait_pollable, ExecutorError, PollRace, Pollable, ResponseOutparamGuard,
    ResponseWriteError, WasiHttpConfig, WasiHttpExchange, WasiIncomingBody, WasiInputStream,
    WasiMethod, WasiOutgoingBody, WasiOutgoingResponse, WasiOutputStream, WasiStreamError,
};
use nativeview_rpc::{
    decode_protocol_error_json, procedures, BoxFuture, CborCodec, RpcCodec, RpcStatus,
    CONTENT_TYPE_CBOR, ERROR_KIND_PROTOCOL, HEADER_ERROR_KIND,
};
use nativeview_server::{
    extract_credential, AuthCredential, AuthError, AuthResolver, CorsPolicy, CsrfPolicy, Cx,
    RpcRegistry, Server, ServerConfig,
};

fn encode_cbor<T: minicbor::Encode<()> + for<'b> minicbor::Decode<'b, ()>>(val: &T) -> Vec<u8> {
    let mut buf = Vec::new();
    CborCodec::default()
        .encode_into(val, &mut buf)
        .expect("encode test CBOR payload");
    buf
}

fn decode_cbor<T: minicbor::Encode<()> + for<'b> minicbor::Decode<'b, ()>>(bytes: &[u8]) -> T {
    CborCodec::default()
        .decode_bounded(bytes)
        .expect("decode test CBOR payload")
}

procedures! {
    query Echo = "exec.v1.Test/Echo" (String) -> String, ();
    query StalledProc = "exec.v1.Test/Stalled" (u32) -> u32, ();
    query AsyncPollProc = "exec.v1.Test/AsyncPoll" (u32) -> u32, ();
    query YieldManyProc = "exec.v1.Test/YieldMany" (u32) -> u32, ();
}

#[derive(Clone, Copy)]
struct TestAuth {
    stall: bool,
}

impl AuthResolver<(), ()> for TestAuth {
    fn resolve<'a>(
        &'a self,
        _state: &'a (),
        headers: &'a http::HeaderMap,
    ) -> BoxFuture<'a, Result<(), AuthError>> {
        let stall = self.stall;
        let ok = matches!(
            extract_credential(headers, "sid"),
            AuthCredential::Bearer("secret-bearer")
        );
        Box::pin(async move {
            if stall {
                core::future::pending::<()>().await;
            }
            if ok {
                Ok(())
            } else {
                Err(AuthError::unauthenticated("unauthorized"))
            }
        })
    }
}

struct YieldN(usize);
impl Future for YieldN {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.0 == 0 {
            Poll::Ready(())
        } else {
            self.0 -= 1;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

struct SpinSelfWake;
impl Future for SpinSelfWake {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}

fn build_server(stall_auth: bool) -> Server<(), (), TestAuth> {
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<Echo, _, _>(|_cx: Cx<(), ()>, msg: String| async move { Ok(msg) });
    reg.register::<StalledProc, _, _>(|_cx: Cx<(), ()>, _v: u32| async move {
        core::future::pending::<()>().await;
        Ok(0)
    });
    reg.register::<AsyncPollProc, _, _>(|_cx: Cx<(), ()>, v: u32| async move {
        wait_pollable(Pollable::after_polls(2))
            .await
            .map_err(|_| ())?;
        Ok(v.wrapping_mul(2))
    });
    reg.register::<YieldManyProc, _, _>(|_cx: Cx<(), ()>, n: u32| async move {
        YieldN(n as usize).await;
        Ok(n)
    });

    Server::new(
        (),
        reg.build(),
        TestAuth { stall: stall_auth },
        CsrfPolicy::allow_origins(["https://app.example.test"]),
        ServerConfig::default().with_cors(CorsPolicy::allow_origins(["https://app.example.test"])),
    )
}

fn assert_clean(rep: &MockExchangeReport) {
    let violations = rep.invariant_violations();
    assert!(
        violations.is_empty(),
        "WASI invariant violations: {violations:?}\nreport={rep:#?}"
    );
}

#[test]
fn polling_pollables_or_async_handler_outside_block_on_never_blocks_and_returns_typed_error() {
    let waker = core::task::Waker::noop();
    let mut cx = Context::from_waker(waker);

    // 1. WaitPollable polled outside block_on returns NoActiveReactor immediately (even for never()).
    let mut fut_one = std::pin::pin!(wait_pollable(Pollable::never()));
    assert_eq!(
        fut_one.as_mut().poll(&mut cx),
        Poll::Ready(Err(ExecutorError::NoActiveReactor))
    );

    // 2. WaitEitherPollable polled outside block_on returns NoActiveReactor immediately.
    let mut fut_two = std::pin::pin!(wait_either_pollable(Pollable::never(), Pollable::never()));
    assert_eq!(
        fut_two.as_mut().poll(&mut cx),
        Poll::Ready(Err(ExecutorError::NoActiveReactor))
    );

    // 3. handle_exchange_async polled outside block_on on a suspended body NEVER blocks:
    //    emits HTTP 500 with CORS headers and clean resource drops!
    let server = build_server(false);
    let (ex, handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("authorization", "Bearer secret-bearer")
        .with_body_steps([MockReadStep::Pending { polls: usize::MAX }]);
    let mut fut = std::pin::pin!(handle_exchange_async(&server, ex, WasiHttpConfig::new()));
    assert_eq!(fut.as_mut().poll(&mut cx), Poll::Ready(Ok(())));
    let rep = handle.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(500));
    assert_eq!(
        rep.header_values("access-control-allow-origin"),
        vec![b"https://app.example.test".as_slice()]
    );

    // 4. handle_exchange_async polled outside block_on when outgoing stream requires backpressure
    //    returns Err(ResponseWriteError::Executor(ExecutorError::NoActiveReactor)) cleanly.
    let (ex, handle_out) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(encode_cbor(&"0123456789abcdef".to_owned()))
        .with_write_budget(4, 1, 1);
    let mut fut_out = std::pin::pin!(handle_exchange_async(&server, ex, WasiHttpConfig::new()));
    assert_eq!(
        fut_out.as_mut().poll(&mut cx),
        Poll::Ready(Err(ResponseWriteError::Executor(
            ExecutorError::NoActiveReactor
        )))
    );
    let rep_out = handle_out.report();
    assert!(!rep_out.dropped_output_stream_with_live_pollable);
    assert!(!rep_out.finished_or_dropped_outgoing_body_with_live_stream);

    // 5. Driving handle_exchange_async INSIDE block_on succeeds end-to-end across suspended polls.
    let (ex, h_ok) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/AsyncPoll"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(encode_cbor(&21u32))
        .with_write_budget(4, 1, 1);
    block_on(handle_exchange_async(&server, ex, WasiHttpConfig::new()))
        .unwrap()
        .unwrap();
    let rep = h_ok.report();
    assert_clean(&rep);
    assert_eq!(decode_cbor::<u32>(&rep.body), 42);
}

#[test]
fn body_timeouts_zero_duration_mid_chunk_expiry_and_stalled_no_timeout() {
    let server = build_server(false);

    // 1. Duration::ZERO times out BEFORE reading even an already-buffered body -> 408 + CORS.
    let (ex, h_zero) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(encode_cbor(&"buffered".to_owned()));
    handle_exchange(
        &server,
        ex,
        WasiHttpConfig::new().with_body_read_timeout(Some(Duration::ZERO)),
    )
    .unwrap();
    let rep = h_zero.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(408));
    assert_eq!(
        rep.header_values("access-control-allow-origin"),
        vec![b"https://app.example.test".as_slice()]
    );

    // 2. Deadline expires BETWEEN consecutive non-empty chunks -> 408 + CORS + clean drop order.
    let (ex, h_mid) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("authorization", "Bearer secret-bearer")
        .with_clock(MockClock::new(1_000_000))
        .with_body_steps([
            MockReadStep::ChunkThenAdvanceClock {
                data: vec![0x68, b'a', b'b', b'c'],
                advance_ns: 60_000_000, // 60ms > 50ms timeout
            },
            MockReadStep::Chunk(vec![b'd', b'e', b'f', b'g', b'h']),
        ]);
    handle_exchange(
        &server,
        ex,
        WasiHttpConfig::new().with_body_read_timeout(Some(Duration::from_millis(50))),
    )
    .unwrap();
    let rep = h_mid.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(408));
    assert_eq!(
        rep.header_values("access-control-allow-origin"),
        vec![b"https://app.example.test".as_slice()]
    );

    // 3. Pending stream raced against MockClock timer -> 408 + CORS.
    let (ex, h_race) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("authorization", "Bearer secret-bearer")
        .with_clock(MockClock::new(10_000).with_timer_polls(2))
        .with_body_steps([MockReadStep::Pending { polls: usize::MAX }]);
    handle_exchange(
        &server,
        ex,
        WasiHttpConfig::new().with_body_read_timeout(Some(Duration::from_millis(50))),
    )
    .unwrap();
    let rep = h_race.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(408));
    let (code, _) = decode_protocol_error_json(408, &rep.body);
    assert_eq!(code, RpcStatus::RequestTimeout);

    // 4. Stalled read_bounded_body with `timeout: None` + `Pending { polls: usize::MAX }`:
    //    reactor detects stalled poll -> 500 + CORS headers + clean InputStream/IncomingBody drop!
    let (ex, h_stall) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("authorization", "Bearer secret-bearer")
        .with_body_steps([MockReadStep::Pending { polls: usize::MAX }]);
    handle_exchange(
        &server,
        ex,
        WasiHttpConfig::new().with_body_read_timeout(None),
    )
    .unwrap();
    let rep = h_stall.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(500));
    assert_eq!(
        rep.header_values("access-control-allow-origin"),
        vec![b"https://app.example.test".as_slice()]
    );
}

#[test]
fn stalled_handler_preserves_cors_headers_and_self_wake_limits_work() {
    let server = build_server(false);
    let body = encode_cbor(&1u32);

    // 1. Stalled RPC handler on CORS-admitted Origin preserves Access-Control-Allow-Origin on 500.
    let (ex, h_proc) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Stalled"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(body.clone());
    handle_exchange(&server, ex, WasiHttpConfig::new()).unwrap();

    let rep = h_proc.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(500));
    assert_eq!(
        rep.header_values(HEADER_ERROR_KIND),
        vec![ERROR_KIND_PROTOCOL.as_bytes()]
    );
    assert_eq!(
        rep.header_values("access-control-allow-origin"),
        vec![b"https://app.example.test".as_slice()]
    );
    let (code, msg) = decode_protocol_error_json(500, &rep.body);
    assert_eq!(code, RpcStatus::Internal);
    assert!(msg.contains("stalled"));

    // 2. Stalled AuthResolver fails closed with 500 and never consumes body.
    let auth_stalled = build_server(true);
    let (ex, h_auth) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(body);
    handle_exchange(&auth_stalled, ex, WasiHttpConfig::new()).unwrap();
    let rep = h_auth.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(500));
    assert!(!rep.body_consumed);

    // 3. Legitimate cooperatively yielding handler (> old 65k cap when uncapped, and 500 yields by default).
    let (ex, h_yield) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/YieldMany"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(encode_cbor(&500u32));
    handle_exchange(&server, ex, WasiHttpConfig::new().with_max_self_wakes(None)).unwrap();
    let rep = h_yield.report();
    assert_clean(&rep);
    assert_eq!(decode_cbor::<u32>(&rep.body), 500);

    // 4. SpinSelfWake fails closed fast under self-wake limit; re-entrant block_on fails closed.
    assert_eq!(
        block_on_with_self_wake_limit(SpinSelfWake, Some(64)),
        Err(ExecutorError::StalledFuture)
    );
    assert_eq!(
        block_on(core::future::pending::<()>()),
        Err(ExecutorError::StalledFuture)
    );
    let reentrant = block_on(async { block_on(async { 1u8 }) }).unwrap();
    assert_eq!(reentrant, Err(ExecutorError::ReentrantBlockOn));

    // 5. Multi-pollable race outcomes (First, Second, Both).
    let races = block_on(async {
        let r1 = wait_either_pollable(Pollable::after_polls(1), Pollable::after_polls(4))
            .await
            .unwrap();
        let r2 = wait_either_pollable(Pollable::after_polls(5), Pollable::after_polls(2))
            .await
            .unwrap();
        let r3 = wait_either_pollable(Pollable::after_polls(3), Pollable::after_polls(3))
            .await
            .unwrap();
        (r1, r2, r3)
    })
    .unwrap();
    assert_eq!(races, (PollRace::First, PollRace::Second, PollRace::Both));

    // 6. Concurrent >4 pollables exercising waiting_overflow, PollIndices::overflow, and ready_overflow.
    struct JoinAllPollables<F> {
        futures: Vec<Option<F>>,
        done: usize,
    }
    impl<F: Future<Output = Result<(), ExecutorError>> + Unpin> Future for JoinAllPollables<F> {
        type Output = Result<usize, ExecutorError>;
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            let mut newly_done = 0usize;
            for slot in &mut self.futures {
                let Some(fut) = slot.as_mut() else {
                    continue;
                };
                match Pin::new(fut).poll(cx) {
                    Poll::Ready(Ok(())) => {
                        *slot = None;
                        newly_done += 1;
                    }
                    Poll::Ready(Err(err)) => return Poll::Ready(Err(err)),
                    Poll::Pending => {}
                }
            }
            self.done += newly_done;
            if self.done == self.futures.len() {
                Poll::Ready(Ok(self.done))
            } else {
                Poll::Pending
            }
        }
    }

    let staggered = block_on(JoinAllPollables {
        futures: (1usize..=6).map(|n| Some(wait_pollable(Pollable::after_polls(n)))).collect(),
        done: 0,
    })
    .unwrap()
    .unwrap();
    assert_eq!(staggered, 6);

    let simultaneous = block_on(JoinAllPollables {
        futures: (0..6).map(|_| Some(wait_pollable(Pollable::after_polls(2)))).collect(),
        done: 0,
    })
    .unwrap()
    .unwrap();
    assert_eq!(simultaneous, 6);
}

#[test]
fn outgoing_failure_injection_paths_preserve_wasi_resource_invariants() {
    let server = build_server(false);
    let body = encode_cbor(&"0123456789abcdef0123456789abcdef".to_owned());

    // 1. Mid-stream write failure (`with_fail_on_write_after`).
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let res = handle_exchange(
        &server,
        ex.with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_body(body.clone())
            .with_write_budget(8, 1, 1)
            .with_fail_on_write_after(10),
        WasiHttpConfig::new(),
    );
    assert!(matches!(res, Err(ResponseWriteError::Stream(_))));
    let rep = h.report();
    assert_clean(&rep);
    assert!(rep.outgoing_write_aborted);
    assert!(!rep.outgoing_finished);

    // 2. check_write returns StreamError::Closed.
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let res = handle_exchange(
        &server,
        ex.with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_body(body.clone())
            .with_fail_check_write(WasiStreamError::Closed),
        WasiHttpConfig::new(),
    );
    assert!(matches!(
        res,
        Err(ResponseWriteError::Stream(WasiStreamError::Closed))
    ));
    assert_clean(&h.report());

    // 3. flush returns StreamError::LastOperationFailed.
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let res = handle_exchange(
        &server,
        ex.with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_body(body.clone())
            .with_fail_flush(WasiStreamError::LastOperationFailed("flush reset".into())),
        WasiHttpConfig::new(),
    );
    assert!(matches!(res, Err(ResponseWriteError::Stream(_))));
    assert_clean(&h.report());

    // 4. Fields::append failure -> ResponseOutparam receives internal error strictly once.
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let res = handle_exchange(
        &server,
        ex.with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_body(body.clone())
            .with_fail_fields_append("forbidden header"),
        WasiHttpConfig::new(),
    );
    assert!(matches!(res, Err(ResponseWriteError::HeaderError(_))));
    let rep = h.report();
    assert_clean(&rep);
    assert!(rep.response_internal_error.is_some());

    // 5. set_status_code failure -> ResponseOutparam receives internal error strictly once.
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let res = handle_exchange(
        &server,
        ex.with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_body(body.clone())
            .with_fail_set_status_code(),
        WasiHttpConfig::new(),
    );
    assert!(matches!(res, Err(ResponseWriteError::InvalidStatus(_))));
    assert_clean(&h.report());

    // 6. OutgoingResponse::body failure -> ResponseOutparam receives internal error strictly once.
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let res = handle_exchange(
        &server,
        ex.with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_body(body.clone())
            .with_fail_outgoing_body(),
        WasiHttpConfig::new(),
    );
    assert!(matches!(res, Err(ResponseWriteError::BodyUnavailable)));
    assert_clean(&h.report());

    // 7. OutgoingBody::write failure -> clean abort after set_ok.
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/exec.v1.Test/Echo"),
    );
    let res = handle_exchange(
        &server,
        ex.with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_body(body)
            .with_fail_outgoing_stream(),
        WasiHttpConfig::new(),
    );
    assert!(matches!(res, Err(ResponseWriteError::StreamUnavailable)));
    assert_clean(&h.report());
}

#[test]
fn mock_exchange_positive_probes_detect_every_wasi_violation_class() {
    // 1. Dropping ResponseOutparamGuard unset emits internal error exactly once.
    let (mut ex, h_drop) = MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/"));
    {
        let out = ex.take_response_outparam().unwrap();
        let _guard = ResponseOutparamGuard::new(out);
    }
    let rep = h_drop.report();
    assert_eq!(rep.response_set_count, 1);
    assert!(rep.response_internal_error.is_some());

    // 2. Writing before set_ok AND finishing OutgoingBody while OutputStream is live.
    let (mut ex, h_order) = MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/"));
    let out = ex.take_response_outparam().unwrap();
    let resp = ex.new_outgoing_response(ex.new_fields());
    let body = resp.body().unwrap();
    let stream = body.write().unwrap();
    let _ = stream.write(b"premature");
    let _ = body.finish();
    drop(stream);
    ResponseOutparamGuard::new(out).set_ok(resp);
    let v = h_order.report().invariant_violations();
    assert!(v.iter().any(|s| s.contains("BEFORE writing")), "{v:?}");
    assert!(v.iter().any(|s| s.contains("child OutputStream")), "{v:?}");

    // 3. Dropping InputStream while child Pollable is alive + finishing IncomingBody with live stream.
    let (mut ex, h_in) = MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/"));
    let in_body = ex.consume_body().unwrap();
    let in_stream = in_body.stream().unwrap();
    let in_poll = in_stream.subscribe();
    in_body.finish();
    drop(in_stream);
    drop(in_poll);
    let v = h_in.report().invariant_violations();
    assert!(v.iter().any(|s| s.contains("InputStream dropped while child Pollable")), "{v:?}");
    assert!(v.iter().any(|s| s.contains("child InputStream")), "{v:?}");

    // 4. Dropping OutputStream while child Pollable is alive.
    let (mut ex, h_out_poll) = MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/"));
    let out = ex.take_response_outparam().unwrap();
    let resp = ex.new_outgoing_response(ex.new_fields());
    let out_body = resp.body().unwrap();
    ResponseOutparamGuard::new(out).set_ok(resp);
    let out_stream = out_body.write().unwrap();
    let out_poll = out_stream.subscribe();
    drop(out_stream);
    drop(out_poll);
    let _ = out_body.finish();
    let v = h_out_poll.report().invariant_violations();
    assert!(v.iter().any(|s| s.contains("OutputStream dropped while child Pollable")), "{v:?}");

    // 5. Dropping subscribed output Pollable WITHOUT awaiting it leaves budget=0 / flush_pending=true
    //    and triggers `dropped_output_stream_with_pending_flush`!
    let (ex, h_flush) = MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/"));
    let mut ex = ex.with_write_budget(4, 1, 1);
    let out = ex.take_response_outparam().unwrap();
    let resp = ex.new_outgoing_response(ex.new_fields());
    let out_body = resp.body().unwrap();
    ResponseOutparamGuard::new(out).set_ok(resp);
    let out_stream = out_body.write().unwrap();
    out_stream.write(b"1234").unwrap();
    assert_eq!(out_stream.check_write().unwrap(), 0);
    // Subscribe and drop WITHOUT awaiting: budget MUST still be 0!
    let unawaited = out_stream.subscribe();
    drop(unawaited);
    assert_eq!(
        out_stream.check_write().unwrap(),
        0,
        "dropping Pollable without awaiting must NOT replenish budget"
    );
    // Flush, subscribe and drop WITHOUT awaiting: flush MUST remain pending and fail invariant!
    out_stream.flush().unwrap();
    let unawaited_flush = out_stream.subscribe();
    drop(unawaited_flush);
    assert_eq!(out_stream.check_write().unwrap(), 0);
    drop(out_stream);
    let _ = out_body.finish();
    let v = h_flush.report().invariant_violations();
    assert!(
        v.iter().any(|s| s.contains("flush was still pending")),
        "expected pending-flush violation, got {v:?}"
    );
}

#[test]
fn reactor_wakes_nested_custom_waker_on_pollable_ready() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};

    struct CountWake(AtomicUsize);
    impl Wake for CountWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    let wakes = Arc::new(CountWake(AtomicUsize::new(0)));
    let custom_waker = Waker::from(Arc::clone(&wakes));
    let mut inner = Box::pin(wait_pollable(Pollable::after_polls(2)));

    let res = block_on(core::future::poll_fn(|_outer_cx| {
        let mut inner_cx = Context::from_waker(&custom_waker);
        match inner.as_mut().poll(&mut inner_cx) {
            Poll::Ready(out) => Poll::Ready(out),
            Poll::Pending => Poll::Pending,
        }
    }))
    .expect("reactor should complete");
    res.expect("wait_pollable should succeed");
    assert_eq!(
        wakes.0.load(Ordering::Acquire),
        1,
        "reactor must wake the custom nested task waker once when its pollable becomes ready"
    );
}

#[test]
fn streaming_response_helpers_chunk_flush_and_deadline_respect_wasi_invariants() {
    use http::StatusCode;
    use nativeview_http_wasip2::testing::MockClock;
    use nativeview_http_wasip2::{
        open_streaming_response, write_stream_chunk_and_flush, write_stream_chunk_until_deadline,
        WasiClock,
    };

    // 1. Multi-chunk write under tight 4-byte budget + flush backpressure.
    let (ex, handle) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/ssr"));
    let mut ex = ex.with_write_budget(4, 1, 1);
    let out = ex.take_response_outparam().unwrap();
    let res = block_on(async {
        let (out_body, out_stream) = open_streaming_response(
            ResponseOutparamGuard::new(out),
            &ex,
            StatusCode::OK,
            &[("Content-Type", "text/html; charset=utf-8")],
        )?;
        write_stream_chunk_and_flush(&out_stream, b"<html><body>").await?;
        write_stream_chunk_and_flush(&out_stream, b"hello</body></html>").await?;
        drop(out_stream);
        out_body
            .finish()
            .map_err(nativeview_http_wasip2::ResponseWriteError::Finish)
    })
    .expect("reactor ok");
    res.expect("streaming write ok");
    let report = handle.report();
    assert!(report.invariant_violations().is_empty(), "{:?}", report.invariant_violations());
    assert_eq!(report.status, Some(200));
    assert_eq!(report.body, b"<html><body>hello</body></html>");
    assert!(report.flush_calls >= 2);

    // 2. Deadline expires cleanly while waiting on stalled output stream, leaving 0 flush violations.
    let clock = MockClock::new(100).with_timer_polls(1);
    let (ex2, handle2) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/ssr"));
    let mut ex2 = ex2.with_write_budget(4, usize::MAX, 0);
    let out2 = ex2.take_response_outparam().unwrap();
    let timed_out = block_on(async {
        let (out_body, out_stream) = open_streaming_response(
            ResponseOutparamGuard::new(out2),
            &ex2,
            StatusCode::OK,
            &[("Content-Type", "text/html; charset=utf-8")],
        )?;
        let wrote = write_stream_chunk_until_deadline(
            &out_stream,
            b"0123456789",
            &clock,
            Some(clock.now_ns() + 50),
        )
        .await?;
        drop(out_stream);
        out_body
            .finish()
            .map_err(nativeview_http_wasip2::ResponseWriteError::Finish)?;
        Ok::<bool, nativeview_http_wasip2::ResponseWriteError>(wrote)
    })
    .expect("reactor ok")
    .expect("deadline exit ok");
    assert!(!timed_out, "write should return Ok(false) when deadline expires");
    let report2 = handle2.report();
    assert!(
        report2.invariant_violations().is_empty(),
        "{:?}",
        report2.invariant_violations()
    );
}
