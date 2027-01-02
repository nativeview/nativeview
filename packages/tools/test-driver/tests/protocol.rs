use nativeview_abi::ColorScheme;
use std::cell::Cell;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use nativeview_reactive::Signal;
use nativeview_store::Length;
use nativeview_test_driver::protocol::{
    DriverClient, DriverRequest, DriverResponse, DriverServer, DriverSession, DriverSpec,
    DriverStep, FixtureNode, Locator, MAX_FRAME_BYTES, ScriptedCase, run_spec_headless,
};
use nativeview_test_driver::suite::{DriverConfig, TestStatus, parse_viewport};
use nativeview_test_driver::{AriaRole, HostDriver, TestDriver};
use nativeview_view::{AriaProps, Node, Text};

#[test]
fn driver_session_executes_interactions_assertions_and_handles_missing_targets_safely() {
    let taps = Rc::new(Cell::new(0u32));
    let taps_cb = Rc::clone(&taps);
    let cfg = DriverConfig {
        viewport: parse_viewport("420x800@2").expect("viewport"),
        polarity: ColorScheme::Dark,
        text_scale: 1.0,
    };
    let driver = TestDriver::with_config(cfg, move || {
        Node::new()
            .width(Length::points(180.0))
            .height(Length::points(48.0))
            .test_id("primary-btn")
            .aria(AriaProps::new().role(AriaRole::Button).label("Continue"))
            .on_press(move |_| taps_cb.set(taps_cb.get() + 1))
            .child(Text("Continue"))
    });
    let mut session = DriverSession::new(driver, cfg.polarity);
    assert_eq!(session.polarity(), ColorScheme::Dark);
    assert_eq!(session.driver().host().viewport().width, 420.0);

    // Role locator with `label: None` matches via TextMatch::Any.
    let by_role = session.execute(&DriverStep::AssertExists {
        target: Locator::Role {
            role: "button".into(),
            label: None,
        },
    });
    assert!(by_role.ok, "{by_role:?}");

    // Tap, double-tap, keyboard focus + Enter, advance clock, rect bounds, a11y, snapshot.
    assert!(
        session
            .execute(&DriverStep::Tap {
                target: Locator::TestId {
                    id: "primary-btn".into()
                }
            })
            .ok
    );
    assert_eq!(taps.get(), 1);
    assert!(
        session
            .execute(&DriverStep::DoubleTap {
                target: Locator::Label {
                    value: "Continue".into()
                }
            })
            .ok
    );
    assert_eq!(taps.get(), 3);
    assert!(
        session
            .execute(&DriverStep::PressKey { key: "Tab".into() })
            .ok
    );
    assert!(
        session
            .execute(&DriverStep::AssertFocused {
                target: Locator::TestId {
                    id: "primary-btn".into()
                }
            })
            .ok
    );
    assert!(
        session
            .execute(&DriverStep::Advance { ms: 32 })
            .ok
    );
    let rect_res = session.execute(&DriverStep::AssertRect {
        target: Locator::TestId {
            id: "primary-btn".into(),
        },
        min_width: Some(150.0),
        min_height: Some(40.0),
        max_width: Some(200.0),
        max_height: Some(60.0),
    });
    assert!(rect_res.ok, "{rect_res:?}");
    let snap = session.execute(&DriverStep::Snapshot);
    assert!(snap.ok && snap.snapshot.as_deref().unwrap_or("").contains("Continue"));

    // Missing targets, bad roles, and non-finite deltas fail gracefully without panicking.
    let missing = session.execute(&DriverStep::Tap {
        target: Locator::TestId {
            id: "missing".into(),
        },
    });
    assert!(!missing.ok);
    let bad_role = session.execute(&DriverStep::AssertExists {
        target: Locator::Role {
            role: "not-a-role".into(),
            label: None,
        },
    });
    assert!(!bad_role.ok);
    let bad_drag = session.execute(&DriverStep::Drag {
        target: Locator::TestId {
            id: "primary-btn".into(),
        },
        dx: f32::NAN,
        dy: 0.0,
    });
    assert!(!bad_drag.ok);
    assert!(
        session
            .execute(&DriverStep::AssertNotExists {
                target: Locator::TestId {
                    id: "missing".into()
                }
            })
            .ok
    );
}

#[test]
fn run_spec_headless_executes_fixture_press_and_reports_pass_fail_skip() {
    let spec = DriverSpec {
        scene: Some(FixtureNode {
            test_id: Some("save".into()),
            role: Some("button".into()),
            label: Some("Save".into()),
            text: Some("Save".into()),
            width: Some(160.0),
            height: Some(48.0),
            pressable: true,
            press_text: Some("Saved".into()),
            children: Vec::new(),
        }),
        cases: vec![
            ScriptedCase {
                name: "press_updates_label".into(),
                skip: false,
                scene: None,
                steps: vec![
                    DriverStep::AssertText {
                        text: "Save".into(),
                    },
                    DriverStep::Tap {
                        target: Locator::TestId { id: "save".into() },
                    },
                    DriverStep::AssertText {
                        text: "Saved".into(),
                    },
                    DriverStep::AssertAccessible,
                ],
            },
            ScriptedCase {
                name: "skipped_case".into(),
                skip: true,
                scene: None,
                steps: vec![DriverStep::AssertText {
                    text: "never-run".into(),
                }],
            },
            ScriptedCase {
                name: "failing_a11y_case".into(),
                skip: false,
                scene: Some(FixtureNode {
                    role: Some("button".into()),
                    width: Some(80.0),
                    height: Some(40.0),
                    ..Default::default()
                }),
                steps: vec![DriverStep::AssertAccessible],
            },
        ],
    };

    let summary =
        run_spec_headless(&spec, DriverConfig::default(), None).expect("run headless spec");
    assert_eq!(summary.total, 3);
    assert_eq!(summary.passed, 1);
    assert_eq!(summary.skipped, 1);
    assert_eq!(summary.failed, 1);
    assert!(!summary.all_passed());
    assert_eq!(summary.tests[0].status, TestStatus::Passed);
    assert_eq!(summary.tests[1].status, TestStatus::Skipped);
    assert_eq!(summary.tests[2].status, TestStatus::Failed);
    assert!(
        summary.tests[2]
            .message
            .as_deref()
            .unwrap_or("")
            .contains("MISSING_NAME")
    );
}

#[test]
fn tcp_driver_server_and_client_roundtrip_list_suite_and_steps() {
    let mut server =
        DriverServer::bind("127.0.0.1:0", DriverConfig::default()).expect("bind server");
    server.register("ui::viewport_check", |cfg| {
        if cfg.viewport.width == 390.0 && cfg.polarity == ColorScheme::Dark {
            Ok(())
        } else {
            Err(format!("unexpected cfg: {:?}", cfg))
        }
    });
    server.register("ui::expected_failure", |_| Err("boom".to_owned()));
    let addr = server.local_addr().expect("local addr");

    let handle = thread::spawn(move || {
        let driver = TestDriver::new(|| {
            Node::new()
                .width(Length::points(120.0))
                .height(Length::points(44.0))
                .test_id("cta")
                .aria(AriaProps::new().role(AriaRole::Button).label("Go"))
                .child(Text("Go"))
        });
        let mut session = DriverSession::new(driver, ColorScheme::Light);
        server
            .serve_one(Some(&mut session))
            .expect("serve client");
    });

    let mut client =
        DriverClient::connect(&addr.to_string(), Duration::from_secs(5)).expect("connect");
    let pong = client.call(&DriverRequest::Ping).expect("ping");
    assert!(matches!(pong, DriverResponse::Pong { .. }));

    let listed = client.list().expect("list");
    assert_eq!(listed, vec!["ui::viewport_check", "ui::expected_failure"]);

    let filtered = client
        .run_suite(
            Some("viewport".into()),
            Some("390x844".into()),
            Some(ColorScheme::Dark),
        )
        .expect("run filtered suite");
    assert_eq!(filtered.total, 1);
    assert_eq!(filtered.passed, 1);
    assert_eq!(filtered.polarity, Some(ColorScheme::Dark));
    assert!(filtered.all_passed());

    let step_resp = client
        .call(&DriverRequest::Step {
            step: DriverStep::AssertExists {
                target: Locator::TestId { id: "cta".into() },
            },
        })
        .expect("step");
    assert!(matches!(
        step_resp,
        DriverResponse::StepResult { result } if result.ok
    ));

    client.close();
    handle.join().expect("server thread exit");
}

#[test]
fn socket_rejects_non_loopback_binds_and_connects_and_supports_localhost_dual_stack() {
    let bind_err = DriverServer::bind("0.0.0.0:0", DriverConfig::default())
        .err()
        .expect("0.0.0.0 must be rejected");
    assert!(bind_err.contains("loopback"), "{bind_err}");

    let conn_err = DriverClient::connect("192.0.2.1:4100", Duration::from_millis(200))
        .err()
        .expect("non-loopback client address must be rejected");
    assert!(conn_err.contains("loopback"), "{conn_err}");

    let server =
        DriverServer::bind("127.0.0.1:0", DriverConfig::default()).expect("bind ipv4 loopback");
    let port = server.local_addr().expect("local addr").port();
    let handle = thread::spawn(move || {
        let _ = server.serve_one::<nativeview_test_driver::Headless>(None);
    });

    // `localhost` often resolves `::1` before `127.0.0.1`; client must try all loopback addrs.
    let mut client = DriverClient::connect(&format!("localhost:{port}"), Duration::from_secs(3))
        .expect("connect via localhost");
    let pong = client.call(&DriverRequest::Ping).expect("ping via localhost");
    assert!(matches!(pong, DriverResponse::Pong { .. }));
    client.close();
    handle.join().expect("server thread exit");
}

#[test]
fn socket_handles_non_utf8_oversized_frames_panicking_tests_and_idle_timeout() {
    // 1. Non-UTF-8 frame returns DriverResponse::Error without aborting serve_one; panicking
    //    registered test converts into TestStatus::Failed instead of crashing server thread.
    let mut server =
        DriverServer::bind("127.0.0.1:0", DriverConfig::default()).expect("bind server");
    server.register("panic::assertion", |_| {
        panic!("simulated assert_eq failure");
    });
    let addr = server.local_addr().expect("addr");
    let handle = thread::spawn(move || {
        server
            .serve_one::<nativeview_test_driver::Headless>(None)
            .expect("serve_one should survive non-UTF-8 and panicking tests");
    });

    let mut raw = TcpStream::connect(addr).expect("raw connect");
    raw.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    raw.write_all(&[0xff, 0xfe, b'\n']).expect("send non-utf8");
    raw.flush().unwrap();
    let mut reader = BufReader::new(raw.try_clone().unwrap());
    let mut resp_line = String::new();
    reader.read_line(&mut resp_line).expect("read utf8 error");
    let err_resp: DriverResponse = serde_json::from_str(resp_line.trim()).expect("parse error");
    assert!(
        matches!(err_resp, DriverResponse::Error { ref message } if message.contains("UTF-8")),
        "{err_resp:?}"
    );

    // Server is still alive and catches panics inside registered tests as TestStatus::Failed.
    raw.write_all(b"{\"cmd\":\"run_suite\"}\n").unwrap();
    raw.flush().unwrap();
    resp_line.clear();
    reader.read_line(&mut resp_line).expect("read suite");
    let suite_resp: DriverResponse = serde_json::from_str(resp_line.trim()).expect("parse suite");
    match suite_resp {
        DriverResponse::Suite { summary } => {
            assert_eq!(summary.failed, 1);
            assert_eq!(summary.tests[0].status, TestStatus::Failed);
            assert!(
                summary.tests[0]
                    .message
                    .as_deref()
                    .unwrap_or("")
                    .contains("simulated assert_eq failure")
            );
        }
        other => panic!("expected Suite response, got {other:?}"),
    }
    raw.write_all(b"{\"cmd\":\"close\"}\n").unwrap();
    raw.flush().unwrap();
    handle.join().expect("server thread cleanly joined");

    // 2. Oversized frame returns structured DriverResponse::Error without OOM.
    let over_server =
        DriverServer::bind("127.0.0.1:0", DriverConfig::default()).expect("bind oversized server");
    let over_addr = over_server.local_addr().expect("addr");
    let over_handle = thread::spawn(move || {
        let _ = over_server.serve_one::<nativeview_test_driver::Headless>(None);
    });
    let mut over_stream = TcpStream::connect(over_addr).expect("connect oversized");
    over_stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let target_bytes = MAX_FRAME_BYTES + 16;
    let chunk = vec![b'a'; 64 * 1024];
    let mut sent = 0usize;
    while sent < target_bytes {
        let to_send = (target_bytes - sent).min(chunk.len());
        if over_stream.write_all(&chunk[..to_send]).is_err() {
            break;
        }
        sent += to_send;
    }
    let _ = over_stream.write_all(b"\n");
    let _ = over_stream.flush();
    let _ = over_stream.shutdown(std::net::Shutdown::Write);
    let mut over_reader = BufReader::new(over_stream);
    let mut over_line = String::new();
    over_reader
        .read_line(&mut over_line)
        .expect("read oversized error");
    let over_resp: DriverResponse =
        serde_json::from_str(over_line.trim()).expect("parse oversized error");
    assert!(
        matches!(over_resp, DriverResponse::Error { ref message } if message.contains("exceeded")),
        "{over_resp:?}"
    );
    over_handle.join().expect("oversized server joined");

    // 3. Server read timeout cleanly aborts stalled client connections.
    let timeout_server = DriverServer::bind("127.0.0.1:0", DriverConfig::default())
        .expect("bind timeout server")
        .with_io_timeout(Duration::from_millis(120));
    let timeout_addr = timeout_server.local_addr().expect("addr");
    let t0 = Instant::now();
    let _idle_client = TcpStream::connect(timeout_addr).expect("connect idle client");
    let timeout_res = timeout_server.serve_one::<nativeview_test_driver::Headless>(None);
    assert!(timeout_res.is_err(), "idle client must hit server read timeout");
    assert!(t0.elapsed() < Duration::from_secs(3));
}

#[test]
fn double_tap_collapsing_target_and_invalid_bounds_or_fixture_fail_safely() {
    // DoubleTap where tap 1 collapses the button to 0x0 must return ok=false, never panic.
    let driver = TestDriver::new(|| {
        let visible = Signal::new(true);
        Node::new()
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .child(
                Node::new()
                    .width(move || Length::points(if visible.get() { 120.0 } else { 0.0 }))
                    .height(move || Length::points(if visible.get() { 44.0 } else { 0.0 }))
                    .test_id("vanish")
                    .aria(AriaProps::new().role(AriaRole::Button).label("Vanish"))
                    .on_press(move |_| visible.set(false))
                    .child(Text("Vanish")),
            )
    });
    let mut session = DriverSession::new(driver, ColorScheme::Light);
    let res = session.execute(&DriverStep::DoubleTap {
        target: Locator::TestId {
            id: "vanish".into(),
        },
    });
    assert!(!res.ok, "collapsing button on tap 1 must fail safely: {res:?}");

    // AssertRect rejects non-finite bounds and inverted min > max.
    let static_driver = TestDriver::new(|| {
        Node::new()
            .width(Length::points(100.0))
            .height(Length::points(40.0))
            .test_id("box")
    });
    let mut static_session = DriverSession::new(static_driver, ColorScheme::Light);
    let nan_bound = static_session.execute(&DriverStep::AssertRect {
        target: Locator::TestId { id: "box".into() },
        min_width: Some(f32::NAN),
        min_height: None,
        max_width: None,
        max_height: None,
    });
    assert!(!nan_bound.ok && nan_bound.detail.as_deref().unwrap_or("").contains("finite"));

    let inverted = static_session.execute(&DriverStep::AssertRect {
        target: Locator::TestId { id: "box".into() },
        min_width: Some(150.0),
        min_height: None,
        max_width: Some(50.0),
        max_height: None,
    });
    assert!(!inverted.ok && inverted.detail.as_deref().unwrap_or("").contains("exceeds"));

    // FixtureNode rejects negative, NaN, and infinite dimensions.
    for (w, h) in [
        (Some(-1.0), Some(10.0)),
        (Some(f32::NAN), Some(10.0)),
        (Some(10.0), Some(f32::INFINITY)),
    ] {
        let bad_spec = DriverSpec {
            scene: Some(FixtureNode {
                width: w,
                height: h,
                ..Default::default()
            }),
            cases: Vec::new(),
        };
        assert!(
            run_spec_headless(&bad_spec, DriverConfig::default(), None).is_err(),
            "fixture ({w:?}, {h:?}) must be rejected"
        );
    }
}
