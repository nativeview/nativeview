use super::*;

#[test]
fn flags_app_wrappers_that_drop_close_requests() {
    let src = r#"
            impl NvApp for Dropping {
                fn dispatch_events(&mut self, e: ValidatedEvents<'_>) -> bool { self.surface.dispatch_events(e) }
            }
            impl nv_runtime::RuntimeApp for Forwarding {
                fn dispatch_events(&mut self, e: ValidatedEvents<'_>) -> bool { self.app.dispatch_events(e) }
                fn take_close_request(&mut self) -> bool { self.app.take_close_request() }
                fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome { self.app.take_key_outcome() }
                fn take_default_prevented(&mut self) -> bool { self.app.take_default_prevented() }
                fn drain_pointer_capture_requests(&mut self, s: &mut dyn FnMut(PointerCaptureRequest)) { self.app.drain_pointer_capture_requests(s) }
            }
            impl NvApp for DroppingUnconsumedKey {
                fn dispatch_events(&mut self, e: ValidatedEvents<'_>) -> bool { self.surface.dispatch_events(e) }
                fn take_close_request(&mut self) -> bool { self.surface.take_close_request() }
                fn take_default_prevented(&mut self) -> bool { self.surface.take_default_prevented() }
                fn drain_pointer_capture_requests(&mut self, s: &mut dyn FnMut(PointerCaptureRequest)) { self.surface.drain_pointer_capture_requests(s) }
            }
            impl DesktopApp for Leaf {
                fn dispatch_events(&mut self, e: ValidatedEvents<'_>) -> bool { self.count += e.len(); true }
            }
            impl Other for NotAnApp {
                fn dispatch_events(&mut self, e: ValidatedEvents<'_>) -> bool { self.inner.dispatch_events(e) }
            }
        "#;
    let ast = syn::parse_file(src).expect("parse");
    let mut out = Vec::new();
    scan_close_request_forwarding("fake.rs", src, &ast, &mut out);
    assert_eq!(out.len(), 5, "{out:?}");
    assert!(out.iter().any(|v| v.snippet.contains("Dropping") && v.reason.contains("take_default_prevented")), "{out:?}");
    assert!(out.iter().any(|v| v.snippet.contains("Dropping") && v.reason.contains("drain_pointer_capture_requests")), "{out:?}");
    assert!(out.iter().any(|v| v.snippet.contains("Dropping") && v.reason.contains("take_close_request")), "{out:?}");
    assert!(out.iter().any(|v| v.snippet.contains("Dropping") && v.reason.contains("take_key_outcome")), "{out:?}");
    assert!(out.iter().any(|v| v.snippet.contains("DroppingUnconsumedKey") && v.reason.contains("take_key_outcome")), "{out:?}");
}

fn scan(src: &str) -> Vec<Violation> {
    let ast = syn::parse_file(src).expect("parse");
    let mut out = Vec::new();
    scan_close_key_literals("fake.rs", src, &ast, &mut out);
    out
}

#[test]
fn flags_component_close_key_handlers_and_skips_tests_and_other_keys() {
    let bad = scan(
        r#"
            fn Dialog() {
                let on_key = |key: &str| match key {
                    "Escape" | "Esc" => close(),
                    "GoBack" => close(),
                    "Tab" | "Enter" => {}
                    _ => {}
                };
            }
            #[cfg(test)]
            mod tests { fn t() { let _ = "Escape"; } }
            "#,
    );
    assert_eq!(bad.len(), 2, "`Esc` is no close key: {bad:?}");
    assert!(bad.iter().all(|v| v.reason.contains("[INV:close-request-single-path]")));
    assert!(scan(r#"fn f() { let _ = ("Tab", "Escaped", "esc"); }"#).is_empty());
}

fn scan_host(src: &str) -> Vec<Violation> {
    let mut out = Vec::new();
    scan_host_close_sends("hosts/x/Host.kt", src, &mut out);
    out
}

#[test]
fn host_close_key_literals_are_flagged_outside_comments_and_physical_codes() {
    let scan = |src: &str| {
        let mut out = Vec::new();
        scan_host_close_key_literals("hosts/x/Host.mm", src, &mut out);
        out
    };
    let ok = scan(
        r#"
            out.key = nv::host::CLOSE_KEY_ESCAPE; out.code = "Escape";
            KeyCode::Escape => "Escape",
            c.forwardCloseKey(closeKeyEscape, code: 'Escape', down: true);
            {"code": "Escape", code ="GoBack"}
            [host forwardKey:key code:@"Escape" keyCode:0u flags:0u down:YES];
            NSString *code = @"Escape";
            // Escape ("Escape") is forwarded as a key.
            let _ = ("Escaped", "Esc", "goBack", "Back");
            "#,
    );
    assert!(ok.is_empty(), "{ok:?}");
    let bad = scan(
        r#"
            [host forwardCloseKey:@"Escape" down:YES repeat:NO];
            static NSString *const kCodes[2] = {@"Tab", @"Escape"}; [host forwardKey:@"Escape" code:c];
            onCloseRequest: { controller.forwardCloseKeyPress("GoBack") }
            if (key == 'Escape' || key == "GoBack") {}
            case VK_ESCAPE: out.key = "Escape"; out.code = "Escape"; return out;
            NamedKey::Escape => Some("Escape"),
            ev.keyCode = "Escape"; m(keycode: 'GoBack'); scancode = "Escape"; Code = "Escape";
            "#,
    );
    assert_eq!(bad.len(), 12, "{bad:?}");
    assert!(bad.iter().all(|v| v.reason.contains("[INV:close-request-single-path]")));
}

#[test]
fn host_close_sends_need_a_light_dismiss_gate() {
    // Gated sends, the helper body, comments and a WebSocket `close` listener pass.
    let ok = scan_host(
        r#"
            fun dispatchClose(nodeId: Int): Int {
                return host.send { it.custom(nodeId, now(), "close", null, NO_BUBBLE) }
            }
            if (kind == OverlaySlab.PRESS_LIGHT_DISMISS) dispatchClose(target)
            case OverlayPress.lightDismiss: send(target, 'close');
            // Escape sends "close"? never: it is forwarded as a key.
            ws.addEventListener("close", () => {});
            "#,
    );
    assert!(ok.is_empty(), "{ok:?}");
    // A key handler that closes, a bare helper call and a removed derivation are flagged.
    let bad = scan_host(
        r#"
            if (key == "Escape") surface.send(r -> r.custom(target, now, "close", null, 0));
            override fun onBack() { dispatchClose(topmostDismissibleOverlayId) }
            "#,
    );
    assert_eq!(bad.len(), 3, "{bad:?}");
    assert!(bad.iter().all(|v| v.reason.contains("[INV:close-request-single-path]")));
}

#[test]
fn backend_paths_are_scanned_and_rust_cfg_test_blocks_are_skipped() {
    let sources = [
        (
            "packages/backends/apple/NativeViewAppleHost.mm",
            "[host forwardCloseKey:@\"Escape\" down:YES repeat:NO];\nsend(target, \"close\");\n",
        ),
        (
            "packages/backends/compose/src/main/kotlin/NvSurface.kt",
            "fun onBack() { dispatchClose(topmostDismissibleOverlayId) }\n",
        ),
        (
            "packages/backends/web/src/native_events.rs",
            "fn prod() {}\n#[cfg(test)]\nmod tests { fn t() { let _ = (\"close\", \"Escape\"); } }\n",
        ),
        (
            "packages/backends/skia/src/hit_test.rs",
            "fn prod() { send(target, \"close\"); }\n",
        ),
        (
            "packages/backends/qt/tests/qt_test.cpp",
            "send(target, \"close\"); key = \"Escape\";\n",
        ),
        (
            "packages/packs/standard-flutter/lib/src/bad_pack.dart",
            "void onKey() { forward('Escape'); send(target, 'close'); }\n",
        ),
    ];
    let paths: Vec<&str> = sources.iter().map(|(p, _)| *p).collect();
    let read = |rel: &str| sources.iter().find(|(p, _)| *p == rel).map(|(_, s)| (*s).to_owned());

    let sends = scan_host_sources_in(paths.iter().copied(), HOST_CLOSE_SEND_ROOTS, read, scan_host_close_sends);
    assert!(sends.iter().any(|v| v.path == "packages/backends/apple/NativeViewAppleHost.mm"), "{sends:?}");
    assert!(
        sends.iter().any(|v| v.path == "packages/backends/compose/src/main/kotlin/NvSurface.kt"),
        "{sends:?}"
    );
    assert!(
        sends.iter().any(|v| v.path == "packages/backends/skia/src/hit_test.rs"),
        "production Rust files named hit_test.rs must never be skipped: {sends:?}"
    );
    assert!(
        sends.iter().any(|v| v.path == "packages/packs/standard-flutter/lib/src/bad_pack.dart"),
        "packages/packs/* sources must be scanned for ungated close sends: {sends:?}"
    );
    assert!(
        !sends.iter().any(|v| v.path == "packages/backends/web/src/native_events.rs"),
        "inline #[cfg(test)] block must be skipped: {sends:?}"
    );
    assert!(
        !sends.iter().any(|v| v.path.contains("/tests/")),
        "backend test files must be skipped: {sends:?}"
    );

    let lits = scan_host_sources_in(
        paths.iter().copied(),
        HOST_CLOSE_KEY_LITERAL_ROOTS,
        read,
        scan_host_close_key_literals,
    );
    assert_eq!(lits.len(), 2, "{lits:?}");
    assert!(lits.iter().any(|v| v.path == "packages/backends/apple/NativeViewAppleHost.mm"), "{lits:?}");
    assert!(
        lits.iter().any(|v| v.path == "packages/packs/standard-flutter/lib/src/bad_pack.dart"),
        "packages/packs/* sources must be scanned for close-key literals: {lits:?}"
    );
}
