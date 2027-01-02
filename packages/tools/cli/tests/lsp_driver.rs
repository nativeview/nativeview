use nativeview_abi::ColorScheme;
use std::fs;
use std::io::{BufRead, Read, Write};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nativeview_store::Length;
use nativeview_test_driver::protocol::{
    DriverServer, DriverSession, DriverSpec, DriverStep, FixtureNode, Locator, ScriptedCase,
};
use nativeview_test_driver::suite::{DriverConfig, SuiteSummary, TestStatus};
use nativeview_test_driver::{AriaRole, TestDriver};
use nativeview_view::{AriaProps, Node, Text};
use serde_json::{Value, json};

/// RAII child-process kill guard ensuring spawned `nv` binaries are always terminated and reaped.
struct ChildGuard {
    child: Option<Child>,
}

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self { child: Some(child) }
    }

    fn take(&mut self) -> Option<Child> {
        self.child.take()
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn spawn_lsp_exchange(extra_args: &[&str], messages: &[Value], expected_exit: i32) -> Vec<Value> {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_nv"));
    cmd.arg("lsp")
        .args(extra_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn `nv lsp`");
    let mut stdin = child.stdin.take().expect("take lsp stdin");
    let mut guard = ChildGuard::new(child);

    for msg in messages {
        let body = msg.to_string();
        write!(stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).expect("write LSP frame");
    }
    drop(stdin);

    let output = guard
        .take()
        .expect("child present")
        .wait_with_output()
        .expect("wait `nv lsp`");
    assert_eq!(
        output.status.code(),
        Some(expected_exit),
        "unexpected `nv lsp` exit code; stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Strictly verify every stdout byte belongs to valid Content-Length frames (zero stray bytes).
    let mut cursor = &output.stdout[..];
    let mut decoded = Vec::new();
    while !cursor.is_empty() {
        let mut header = String::new();
        cursor.read_line(&mut header).expect("read Content-Length line");
        let parsed_len = header
            .strip_prefix("Content-Length: ")
            .and_then(|s| s.strip_suffix("\r\n"));
        assert!(
            parsed_len.is_some(),
            "stray or malformed LSP stdout header: {header:?}"
        );
        let len: usize = parsed_len
            .expect("verified Content-Length header")
            .parse()
            .expect("numeric Content-Length");

        let mut sep = [0u8; 2];
        cursor.read_exact(&mut sep).expect("read header separator");
        assert_eq!(&sep, b"\r\n", "missing CRLF header separator");

        let mut body = vec![0u8; len];
        cursor.read_exact(&mut body).expect("read LSP JSON payload");
        let value: Value = serde_json::from_slice(&body).expect("valid JSON-RPC payload");
        assert_eq!(value["jsonrpc"], "2.0");
        decoded.push(value);
    }
    decoded
}

#[test]
fn nv_lsp_stdio_e2e_initialize_diagnostics_hover_shutdown_exit_zero_stray_bytes() {
    let source = "view! { Node(class: \"hovre:flex bg-[#00ff88] items-ce\") }";
    let col = |needle: &str| source[..source.find(needle).unwrap()].encode_utf16().count();
    let uri = "file:///workspace/src/app.rs";

    let responses = spawn_lsp_exchange(
        &["--stdio"],
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
            json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"text":source,"version":1}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":0,"character":col("#00")}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"textDocument/codeAction","params":{"textDocument":{"uri":uri},"range":{"start":{"line":0,"character":col("hovre")},"end":{"line":0,"character":col(":flex")}}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ],
        0,
    );

    assert_eq!(responses.len(), 5, "responses: {responses:?}");
    assert_eq!(responses[0]["id"], 1);
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "nativeview-lsp");
    assert_eq!(responses[0]["result"]["capabilities"]["hoverProvider"], true);
    assert_eq!(responses[1]["method"], "textDocument/publishDiagnostics");
    assert_eq!(responses[1]["params"]["diagnostics"][0]["code"], "invalid-class");
    assert!(
        responses[2]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("#00ff88")
    );
    assert_eq!(
        responses[3]["result"][0]["edit"]["changes"][uri][0]["newText"],
        "hover"
    );
    assert_eq!(responses[4], json!({"jsonrpc":"2.0","id":4,"result":null}));

    // Premature `exit` without `shutdown` exits 1 with zero stdout bytes.
    let premature = spawn_lsp_exchange(&[], &[json!({"jsonrpc":"2.0","method":"exit"})], 1);
    assert!(premature.is_empty());

    // Clean EOF after `initialize` exits 0 cleanly.
    let eof = spawn_lsp_exchange(
        &[],
        &[json!({"jsonrpc":"2.0","id":7,"method":"initialize","params":{}})],
        0,
    );
    assert_eq!(eof.len(), 1);
    assert_eq!(eof[0]["id"], 7);
}

#[test]
fn nv_test_headless_spec_supports_list_filter_viewport_polarity_pass_fail_and_json_schema() {
    let dir = tempfile::tempdir().expect("tempdir");
    let spec_path = dir.path().join("ui-spec.json");
    let spec = DriverSpec {
        scene: Some(FixtureNode {
            test_id: Some("submit".into()),
            role: Some("button".into()),
            label: Some("Submit".into()),
            text: Some("Submit".into()),
            width: Some(160.0),
            height: Some(48.0),
            pressable: true,
            press_text: Some("Submitted".into()),
            children: Vec::new(),
        }),
        cases: vec![
            ScriptedCase {
                name: "form::submit_button".into(),
                skip: false,
                scene: None,
                steps: vec![
                    DriverStep::AssertExists {
                        target: Locator::TestId {
                            id: "submit".into(),
                        },
                    },
                    DriverStep::Tap {
                        target: Locator::TestId {
                            id: "submit".into(),
                        },
                    },
                    DriverStep::AssertText {
                        text: "Submitted".into(),
                    },
                    DriverStep::AssertAccessible,
                ],
            },
            ScriptedCase {
                name: "form::skipped_draft".into(),
                skip: true,
                scene: None,
                steps: vec![],
            },
            ScriptedCase {
                name: "a11y::unnamed_control".into(),
                skip: false,
                scene: Some(FixtureNode {
                    role: Some("button".into()),
                    width: Some(64.0),
                    height: Some(44.0),
                    ..Default::default()
                }),
                steps: vec![DriverStep::AssertAccessible],
            },
        ],
    };
    fs::write(&spec_path, serde_json::to_string_pretty(&spec).unwrap()).unwrap();

    // 1. `--list --json` + `--filter`
    let list_out = Command::new(env!("CARGO_BIN_EXE_nv"))
        .args([
            "test",
            "--driver",
            "headless",
            "--spec",
            spec_path.to_str().unwrap(),
            "--filter",
            "form::",
            "--list",
            "--json",
        ])
        .output()
        .expect("run `nv test --list`");
    assert_eq!(list_out.status.code(), Some(0));
    let listed: Value = serde_json::from_slice(&list_out.stdout).expect("list JSON");
    assert_eq!(listed["total"], 2);
    assert_eq!(
        listed["tests"],
        json!(["form::submit_button", "form::skipped_draft"])
    );

    // 2. Passing filtered run with viewport + dark polarity + JSON schema verification
    let pass_out = Command::new(env!("CARGO_BIN_EXE_nv"))
        .args([
            "test",
            "--driver",
            "headless",
            "--spec",
            spec_path.to_str().unwrap(),
            "--filter",
            "form::",
            "--viewport",
            "390x844@2",
            "--polarity",
            "dark",
            "--json",
        ])
        .output()
        .expect("run passing `nv test`");
    assert_eq!(
        pass_out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&pass_out.stderr)
    );
    let summary: SuiteSummary = serde_json::from_slice(&pass_out.stdout).expect("SuiteSummary JSON");
    assert_eq!(summary.mode, "headless");
    assert_eq!(summary.viewport, "390x844@2");
    assert_eq!(summary.polarity, Some(ColorScheme::Dark));
    assert_eq!(summary.total, 2);
    assert_eq!(summary.passed, 1);
    assert_eq!(summary.failed, 0);
    assert_eq!(summary.skipped, 1);

    // 3. Full run including failing a11y case exits 1 and emits human-readable summary
    let fail_out = Command::new(env!("CARGO_BIN_EXE_nv"))
        .args([
            "test",
            "--driver",
            "headless",
            "--spec",
            spec_path.to_str().unwrap(),
        ])
        .output()
        .expect("run failing `nv test`");
    assert_eq!(fail_out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&fail_out.stdout);
    assert!(stdout.contains("PASS  form::submit_button"), "{stdout}");
    assert!(stdout.contains("SKIP  form::skipped_draft"), "{stdout}");
    assert!(stdout.contains("FAIL  a11y::unnamed_control"), "{stdout}");
    assert!(stdout.contains("Summary: 1 passed, 1 failed, 1 skipped (3 total)"), "{stdout}");
}

#[test]
fn nv_test_socket_mode_drives_live_test_driver_server_end_to_end() {
    let mut server =
        DriverServer::bind("127.0.0.1:0", DriverConfig::default()).expect("bind driver server");
    server.register("nav::dark_mobile", |cfg| {
        if cfg.viewport.width == 390.0 && cfg.polarity == ColorScheme::Dark {
            Ok(())
        } else {
            Err("viewport/polarity mismatch".to_owned())
        }
    });
    server.register("nav::broken", |_| Err("assertion failed".to_owned()));
    let addr = server.local_addr().expect("addr");

    // Serve 2 sequential `nv test` invocations: (1) filtered passing suite, (2) full failing suite.
    let handle = thread::spawn(move || {
        for _ in 0..2 {
            let driver = TestDriver::new(|| {
                Node::new()
                    .width(Length::points(120.0))
                    .height(Length::points(44.0))
                    .test_id("ok")
                    .aria(AriaProps::new().role(AriaRole::Button).label("OK"))
                    .child(Text("OK"))
            });
            let mut session = DriverSession::new(driver, ColorScheme::Light);
            server
                .serve_one(Some(&mut session))
                .expect("serve socket client");
        }
    });

    let driver_arg = format!("socket:{addr}");
    let pass = Command::new(env!("CARGO_BIN_EXE_nv"))
        .args([
            "test",
            "--driver",
            &driver_arg,
            "--filter",
            "dark_mobile",
            "--viewport",
            "390x844",
            "--polarity",
            "dark",
            "--json",
        ])
        .output()
        .expect("run socket pass");
    assert_eq!(pass.status.code(), Some(0));
    let pass_summary: SuiteSummary = serde_json::from_slice(&pass.stdout).expect("pass JSON");
    assert_eq!(pass_summary.mode, "socket");
    assert_eq!(pass_summary.passed, 1);
    assert_eq!(pass_summary.failed, 0);

    let fail = Command::new(env!("CARGO_BIN_EXE_nv"))
        .args(["test", "--driver", &driver_arg, "--json"])
        .output()
        .expect("run socket fail");
    assert_eq!(fail.status.code(), Some(1));
    let fail_summary: SuiteSummary = serde_json::from_slice(&fail.stdout).expect("fail JSON");
    assert_eq!(fail_summary.failed, 2);

    handle.join().expect("server thread finished");
}

#[cfg(unix)]
#[test]
fn nv_test_runner_env_propagation_failure_parsing_and_timeout_exit_codes() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let runner = dir.path().join("fake-runner");
    fs::write(
        &runner,
        r#"#!/bin/sh
for arg in "$@"; do
  if [ "$arg" = "--nocapture" ]; then
    echo "unexpected --nocapture passed to --runner" >&2
    exit 9
  fi
done
if [ "$1" = "--list" ] || [ "$2" = "--list" ]; then
  echo "api::result::env_check: test"
  echo "suite::slow_hang: test"
  exit 0
fi
if [ "$1" = "slow_hang" ]; then
  sleep 30
  exit 0
fi
echo "running 2 tests"
if [ "$NV_TEST_VIEWPORT" = "412x915" ] && [ "$NV_TEST_POLARITY" = "dark" ]; then
  echo "test api::result::env_check ... ok"
else
  echo "test api::result::env_check ... FAILED"
  exit 1
fi
echo "test suite::ignored_one ... ignored"
echo "test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out"
exit 0
"#,
    )
    .unwrap();
    fs::set_permissions(&runner, fs::Permissions::from_mode(0o700)).unwrap();

    // Passing run with env propagation verified.
    let ok = Command::new(env!("CARGO_BIN_EXE_nv"))
        .args([
            "test",
            "--runner",
            runner.to_str().unwrap(),
            "--viewport",
            "412x915",
            "--polarity",
            "dark",
            "--json",
        ])
        .output()
        .expect("run fake runner");
    assert_eq!(
        ok.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let summary: SuiteSummary = serde_json::from_slice(&ok.stdout).expect("runner JSON");
    assert_eq!(summary.passed, 1);
    assert_eq!(summary.skipped, 1);
    assert_eq!(summary.failed, 0);

    // Timeout enforcement kills the hung runner promptly and exits 1 with structured JSON.
    let t0 = Instant::now();
    let timed = Command::new(env!("CARGO_BIN_EXE_nv"))
        .args([
            "test",
            "--runner",
            runner.to_str().unwrap(),
            "--filter",
            "slow_hang",
            "--timeout",
            "1",
            "--json",
        ])
        .output()
        .expect("run timeout test");
    assert!(
        t0.elapsed() < Duration::from_secs(8),
        "timeout did not kill hung runner promptly: {:?}",
        t0.elapsed()
    );
    assert_eq!(timed.status.code(), Some(1));
    let timed_summary: SuiteSummary = serde_json::from_slice(&timed.stdout).expect("timeout JSON");
    assert_eq!(timed_summary.failed, 1);
    assert_eq!(timed_summary.tests[0].status, TestStatus::Failed);
    assert!(
        timed_summary.tests[0]
            .message
            .as_deref()
            .unwrap_or("")
            .contains("timed out")
    );
}

#[test]
fn nv_test_rejects_missing_manifest_malformed_viewport_and_invalid_flags_with_exit_2() {
    let empty = tempfile::tempdir().expect("tempdir");

    let cases: Vec<Vec<String>> = vec![
        vec!["test".into(), empty.path().display().to_string()],
        vec!["test".into(), "--viewport".into(), "not-a-viewport".into()],
        vec!["test".into(), "--viewport".into(), "0x600".into()],
        vec!["test".into(), "--polarity".into(), "ultraviolet".into()],
        vec!["test".into(), "--timeout".into(), "0".into()],
        vec!["test".into(), "--driver".into(), "bogus".into()],
        vec!["test".into(), "--filter=--ignored".into()],
        vec!["test".into(), "--driver".into(), "live".into(), "--viewport".into(), "390x844".into()],
        vec!["test".into(), "--driver".into(), "live".into(), "--polarity".into(), "dark".into()],
        vec!["test".into(), "--driver".into(), "live".into(), empty.path().display().to_string()],
    ];

    for args in cases {
        let out = Command::new(env!("CARGO_BIN_EXE_nv"))
            .args(&args)
            .output()
            .expect("invoke nv test");
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for {args:?}, got {:?}, stderr={}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
