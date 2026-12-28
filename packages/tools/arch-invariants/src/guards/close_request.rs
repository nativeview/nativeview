//! Mechanical `syn` AST guard enforcing `[INV:close-request-single-path]`: an unconsumed
//! `Escape` / `GoBack` key down closes overlays only through the runtime close request
//! (`ValidatedEvent::is_close_request_key_down` -> `LaidOutScene::close_request_events`), never
//! through a component's own key handler.
//!
//! Close-key string literals in non-test `nativeview-ui` sources are allowed only in the widget-internal
//! key policies below, where focus stays on a trigger that owns the key (WAI-ARIA combobox /
//! listbox / tooltip patterns) and the handler consumes it, so no close request follows. Every
//! other component closes through its overlay's `onclose`.
//!
//! Hosts (`hosts/**`, every shell language) forward `Escape` / Back as plain key events and send
//! `close` only for a light dismiss ([`check_host_close_sends`]).
//!
//! An app wrapper (`impl NvApp | RuntimeApp | DesktopApp`) whose `dispatch_events` forwards to an
//! inner app or surface must forward `take_close_request` too: the trait default (`false`) would
//! silently drop every close request of the wrapped app.

use syn::visit::{self, Visit};

use crate::source_files::{is_generated_source, line_in_ranges, rust_cfg_test_ranges};
use crate::{is_cfg_test_attr, line_at, RepoIndex, Violation};

const AUDITED_DIR: &str = "packages/framework/ui/src";

/// Widget-internal key policies that consume a close key themselves (never overlays).
pub const WIDGET_KEY_POLICY_FILES: [&str; 7] = [
    // Collapsible listbox: `Escape` collapses the popup and keeps focus in the input.
    "packages/framework/ui/src/components/selection/combobox_state.rs",
    // Select listbox: `Escape` collapses the popup and keeps focus on the trigger.
    "packages/framework/ui/src/components/selection/select_state.rs",
    // Tooltip trigger: `Escape` hides the hint while focus stays on its trigger.
    "packages/framework/ui/src/components/feedback/tooltip.rs",
    // Mention suggestions: `Escape` dismisses them and keeps focus in the editor.
    "packages/framework/ui/src/text_editing/mentions.rs",
    // Inline button-to-input morph (not an overlay): `Escape` collapses back to the button.
    "packages/framework/ui/src/components/craft/blur_morph.rs",
    // Inline hold-to-confirm button (not an overlay): `Escape` cancels an active hold gesture.
    "packages/framework/ui/src/components/inputs/actions/hold_to_confirm.rs",
    // Schedule drag-to-move/resize state machine (overflow popover closes via Overlay `close`).
    "packages/framework/ui/src/components/schedule/state.rs",
];

/// Reports every close-key string literal outside test code in `rel`.
pub fn scan_close_key_literals(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    if is_cfg_test_attr(&ast.attrs) {
        return;
    }
    struct CloseKeyVisitor<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }
    impl<'ast> Visit<'ast> for CloseKeyVisitor<'_> {
        fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
            if !is_cfg_test_attr(&m.attrs) {
                visit::visit_item_mod(self, m);
            }
        }

        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            if !is_cfg_test_attr(&f.attrs) {
                visit::visit_item_fn(self, f);
            }
        }

        fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
            let value = lit.value();
            if nativeview_abi::is_close_request_key(&value) {
                let ln = lit.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    format!(
                        "Component handles the close key `{value}` itself ([INV:close-request-single-path]); \
                         flag the overlay `CLOSE_ON_ESCAPE` and close it in `onclose` (the runtime close request)"
                    ),
                ));
            }
        }
    }
    let mut visitor = CloseKeyVisitor { rel, raw, out };
    visitor.visit_file(ast);
}

/// Close-key literals in non-test `nativeview-ui` sources outside [`WIDGET_KEY_POLICY_FILES`].
pub fn check_close_request_single_path(idx: &RepoIndex) -> Vec<Violation> {
    let files = idx.rs_files_under(AUDITED_DIR);
    assert!(!files.is_empty(), "expected nativeview-ui sources under {AUDITED_DIR}");
    let mut violations = Vec::new();
    for rel in files {
        if idx.is_test_tooling(&rel) || WIDGET_KEY_POLICY_FILES.contains(&rel.as_str()) {
            continue;
        }
        if let Some(parsed) = idx.parse_rust(&rel) {
            scan_close_key_literals(&rel, &parsed.raw, &parsed.ast, &mut violations);
        }
    }
    violations
}

/// App traits whose implementors report close requests.
pub const APP_TRAITS: [&str; 3] = ["NvApp", "RuntimeApp", "DesktopApp"];

/// Reports every app-trait impl in `ast` whose `dispatch_events` forwards to another
/// `.dispatch_events(..)` call but that does not define `take_close_request`.
pub fn scan_close_request_forwarding(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    struct ForwardCall(bool);
    impl<'ast> Visit<'ast> for ForwardCall {
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            self.0 |= call.method == "dispatch_events";
            visit::visit_expr_method_call(self, call);
        }
    }
    struct ImplVisitor<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }
    impl<'ast> Visit<'ast> for ImplVisitor<'_> {
        fn visit_item_impl(&mut self, imp: &'ast syn::ItemImpl) {
            let is_app = imp
                .trait_
                .as_ref()
                .and_then(|(_, path, _)| path.segments.last())
                .is_some_and(|seg| APP_TRAITS.iter().any(|t| seg.ident == t));
            if is_app {
                let fns = || {
                    imp.items.iter().filter_map(|item| match item {
                        syn::ImplItem::Fn(f) => Some(f),
                        _ => None,
                    })
                };
                let forwards = fns().filter(|f| f.sig.ident == "dispatch_events").any(|f| {
                    let mut call = ForwardCall(false);
                    call.visit_block(&f.block);
                    call.0
                });
                if forwards {
                    let ln = imp.impl_token.span.start().line;
                    if !fns().any(|f| f.sig.ident == "take_close_request") {
                        self.out.push(Violation::new(
                            self.rel,
                            ln,
                            line_at(self.raw, ln),
                            "App wrapper forwards `dispatch_events` but not `take_close_request` \
                             ([INV:close-request-single-path]); the trait default drops every close request"
                                .to_owned(),
                        ));
                    }
                    for (name, dropped) in [
                        ("take_key_outcome", "app key outcomes (unconsumed / `prevent_default()`)"),
                        ("drain_pointer_capture_requests", "app pointer-capture requests"),
                    ] {
                        if !fns().any(|f| f.sig.ident == name) {
                            self.out.push(Violation::new(
                                self.rel,
                                ln,
                                line_at(self.raw, ln),
                                format!(
                                    "App wrapper forwards `dispatch_events` but not `{name}` \
                                     ([INV:close-request-single-path]); the trait default drops {dropped}"
                                ),
                            ));
                        }
                    }
                }
            }
            visit::visit_item_impl(self, imp);
        }
    }
    ImplVisitor { rel, raw, out }.visit_file(ast);
}

/// App wrappers anywhere in the tracked workspace that drop close requests.
pub fn check_close_request_forwarding(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for rel in idx.tracked.iter().filter(|p| p.ends_with(".rs")) {
        if let Some(parsed) = idx.parse_rust_if_contains(rel, "fn dispatch_events") {
            scan_close_request_forwarding(rel, &parsed.raw, &parsed.ast, &mut violations);
        }
    }
    violations
}

/// Host shell sources the host half of the guard reads (every language a shell is written in).
pub const HOST_SOURCE_EXTS: [&str; 11] = [".rs", ".mm", ".m", ".cpp", ".hpp", ".h", ".kt", ".java", ".dart", ".swift", ".ts"];

/// Host-side close-target derivations the runtime's `close_target` / `topmost_modal` scene facts
/// replaced; reintroducing one re-derives policy from overlay flags. The per-item
/// `CLOSE_ON_ESCAPE` accessors are gone from every host runtime for the same reason.
pub const REMOVED_HOST_DERIVATIONS: [&str; 11] = [
    "topmostDismissible",
    "handleBackOrEscape",
    "handleEscapeKey",
    "topmostCloseRequestTarget",
    "topmost_close_request_target",
    "overlay_close_on_escape",
    "closeOnEscape",
    "OnBackPressedCallback",
    "find_topmost_modal",
    "find_modal",
    "keyCode == 53",
];

/// Lines (the send's own included) within which a `close` send must show its light-dismiss gate.
const GATE_WINDOW: usize = 12;

/// Path-only test/generated filter used when no [`RepoIndex`] is available.
///
/// For `.rs` files, file-name substring checks (`fname.contains("test")`) are intentionally
/// avoided so production modules like `packages/backends/skia/src/hit_test.rs` and
/// `packages/backends/headless/src/hit_test.rs` are never skipped; live scans use
/// [`is_host_test_or_generated`] backed by `RepoIndex::is_test_tooling` (`rust_modules`).
pub(crate) fn is_host_test_path(rel: &str) -> bool {
    if is_generated_source(rel) || rel.contains("/generated/") {
        return true;
    }
    let in_test_dir = ["/test/", "/tests/", "/testFixtures/", "/Tests/", "/e2e/", "/androidTest/", "/bench/", "/benches/"]
        .iter()
        .any(|d| rel.contains(d));
    if in_test_dir {
        return true;
    }
    if rel.ends_with(".rs") {
        return false;
    }
    let fname = rel.rsplit('/').next().unwrap_or(rel);
    fname.contains("test") || fname.contains("Test") || fname.contains("probe")
}

/// Live-repository test/generated filter: uses `RepoIndex::is_test_tooling` (`rust_modules`) for
/// `.rs` files so production files like `hit_test.rs` are scanned while `#[cfg(test)]` modules are
/// skipped; uses [`is_host_test_path`] for non-Rust host sources.
pub(crate) fn is_host_test_or_generated(idx: &RepoIndex, rel: &str) -> bool {
    if is_generated_source(rel) || rel.contains("/generated/") {
        return true;
    }
    if rel.ends_with(".rs") {
        return idx.is_test_tooling(rel);
    }
    is_host_test_path(rel)
}

pub(crate) fn is_comment(line: &str) -> bool {
    let t = line.trim_start();
    ["//", "/*", "*", "#"].iter().any(|c| t.starts_with(c))
}

/// `LightDismiss` / `LIGHT_DISMISS` / `lightDismiss` / `light_dismiss`.
#[expect(clippy::disallowed_methods, reason = "cold source-scan lint, not a runtime path")]
fn names_light_dismiss(line: &str) -> bool {
    line.to_ascii_lowercase().replace('_', "").contains("lightdismiss")
}

fn defines_dispatch_close(line: &str) -> bool {
    ["fun dispatchClose(", "func dispatchClose(", "void dispatchClose(", "int dispatchClose("].iter().any(|k| line.contains(k))
}

/// Directory prefixes scanned by [`check_host_close_sends`] (host shells, host runtimes,
/// extracted UI-toolkit backends under `packages/backends/`, and standard packs under
/// `packages/packs/`).
pub const HOST_CLOSE_SEND_ROOTS: &[&str] = &[
    "hosts/",
    "packages/core/host-",
    "packages/backends/",
    "packages/packs/",
];

/// Directory prefixes scanned by [`check_host_close_key_literals`] (host shells, extracted
/// UI-toolkit backends under `packages/backends/`, and standard packs under `packages/packs/`;
/// `packages/core/host-*` is exempt because its key tables spell W3C physical `code` values and
/// its close-key constants are generated).
pub const HOST_CLOSE_KEY_LITERAL_ROOTS: &[&str] = &["hosts/", "packages/backends/", "packages/packs/"];

/// Reports, in host source `raw`: a `close` event send that is neither gated by a light-dismiss
/// outcome nor the body of the `dispatchClose` helper, a `dispatchClose(..)` call without that
/// gate, and any [`REMOVED_HOST_DERIVATIONS`] name. Hosts never close an overlay for a key: they
/// forward `Escape` / `GoBack` and the runtime closes its `close_target`.
pub fn scan_host_close_sends(rel: &str, raw: &str, out: &mut Vec<Violation>) {
    let lines: Vec<&str> = raw.lines().collect();
    let test_ranges = rust_cfg_test_ranges(rel, raw);
    let gated = |i: usize, helper_ok: bool| {
        lines[i.saturating_sub(GATE_WINDOW - 1)..=i]
            .iter()
            .any(|l| names_light_dismiss(l) || (helper_ok && defines_dispatch_close(l)))
    };
    for (i, line) in lines.iter().enumerate() {
        if line_in_ranges(i + 1, &test_ranges) || is_comment(line) {
            continue;
        }
        let mut flag = |why: String| out.push(Violation::new(rel, i + 1, *line, why));
        if (line.contains("\"close\"") || line.contains("'close'")) && !line.contains("addEventListener(") && !gated(i, true) {
            flag("Host sends `close` outside a light-dismiss press outcome ([INV:close-request-single-path]): \
                  forward `Escape` / `GoBack` as a key; the runtime closes its `close_target`"
                .to_owned());
        }
        if line.contains("dispatchClose(") && !defines_dispatch_close(line) && !gated(i, false) {
            flag("`dispatchClose` outside a light-dismiss press outcome ([INV:close-request-single-path])".to_owned());
        }
        if let Some(name) = REMOVED_HOST_DERIVATIONS.iter().find(|n| line.contains(*n)) {
            flag(format!(
                "`{name}` re-derives the close target / modal from overlay flags ([INV:close-request-single-path]): \
                 read the `close_target` / `topmost_modal` scene facts"
            ));
        }
    }
}

fn scan_host_sources_with<'a>(
    files: impl IntoIterator<Item = &'a str>,
    roots: &[&str],
    is_excluded: impl Fn(&str) -> bool,
    read: impl Fn(&str) -> Option<String>,
    scan: fn(&str, &str, &mut Vec<Violation>),
) -> (Vec<Violation>, bool, bool) {
    let mut violations = Vec::new();
    let (mut saw_kt, mut saw_dart) = (false, false);
    for rel in files.into_iter().filter(|p| {
        roots.iter().any(|r| p.starts_with(r))
            && HOST_SOURCE_EXTS.iter().any(|e| p.ends_with(e))
            && !is_excluded(p)
    }) {
        saw_kt |= rel.ends_with(".kt");
        saw_dart |= rel.ends_with(".dart");
        if let Some(raw) = read(rel) {
            scan(rel, &raw, &mut violations);
        }
    }
    (violations, saw_kt, saw_dart)
}

/// Runs `scan` over every non-test host source in `files` under `roots`, reading via `read`.
pub fn scan_host_sources_in<'a>(
    files: impl IntoIterator<Item = &'a str>,
    roots: &[&str],
    read: impl Fn(&str) -> Option<String>,
    scan: fn(&str, &str, &mut Vec<Violation>),
) -> Vec<Violation> {
    scan_host_sources_with(files, roots, is_host_test_path, read, scan).0
}

/// Runs `scan` over every tracked non-test host source under the `roots` prefixes (tracked files
/// only, so the gitignored `.generated.` ones never count).
fn scan_host_sources(idx: &RepoIndex, roots: &[&str], scan: fn(&str, &str, &mut Vec<Violation>)) -> Vec<Violation> {
    let (violations, saw_kt, saw_dart) = scan_host_sources_with(
        idx.tracked.iter().map(String::as_str),
        roots,
        |p| is_host_test_or_generated(idx, p),
        |rel| idx.read_text(rel),
        scan,
    );
    assert!(saw_kt && saw_dart, "host sources missing");
    violations
}

/// Every tracked non-test host and backend source under [`HOST_CLOSE_SEND_ROOTS`] (see
/// [`scan_host_close_sends`]).
pub fn check_host_close_sends(idx: &RepoIndex) -> Vec<Violation> {
    scan_host_sources(idx, HOST_CLOSE_SEND_ROOTS, scan_host_close_sends)
}

/// Whether the quoted literal starting at byte `at` of `line` is a physical-key `code` value
/// (`code = "Escape"`, `code: 'Escape'`, Objective-C `code:@"Escape"`, a `KeyCode::Escape =>
/// "Escape"` table arm): W3C
/// `KeyboardEvent.code` shares the name `Escape` with the key value but is no close-request key.
fn is_physical_code_value(line: &str, at: usize) -> bool {
    // An Objective-C string literal is `@"…"`: the `@` belongs to the literal, not to what precedes it.
    let before = line[..at].strip_suffix('@').unwrap_or(&line[..at]).trim_end();
    // The assigned name is exactly the identifier `code` (`code`, `.code`, `"code"`), never a
    // longer one ending in it (`keyCode`, `keycode`, `scancode`).
    let is_code_field = || {
        let name = before.strip_suffix(['=', ':'])?.trim_end().trim_end_matches(['"', '\'']);
        let rest = name.strip_suffix("code")?;
        Some(!rest.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
    };
    before.trim_start().starts_with("KeyCode::") || is_code_field().unwrap_or(false)
}

/// Reports, in host source `raw`, every close-request key spelled as a string literal
/// (`"Escape"`, `'GoBack'`, `@"Escape"`) outside comments and physical-key `code` values: hosts
/// use the generated constants (C++ `CLOSE_KEY_*`, Swift `CloseRequestKey`, Java / Dart / TS
/// `CLOSE_KEY_*` / `closeKey*`), so the one list in `nativeview_abi::CLOSE_REQUEST_KEYS` stays the only
/// spelling ([INV:close-request-single-path]).
pub fn scan_host_close_key_literals(rel: &str, raw: &str, out: &mut Vec<Violation>) {
    let test_ranges = rust_cfg_test_ranges(rel, raw);
    for (i, line) in raw.lines().enumerate() {
        if line_in_ranges(i + 1, &test_ranges) || is_comment(line) {
            continue;
        }
        for key in nativeview_abi::CLOSE_REQUEST_KEYS {
            for quote in ['"', '\''] {
                let lit = format!("{quote}{key}{quote}");
                for (at, _) in line.match_indices(&lit) {
                    if !is_physical_code_value(line, at) {
                        out.push(Violation::new(
                            rel,
                            i + 1,
                            line,
                            format!(
                                "Host spells the close-request key `{key}` ([INV:close-request-single-path]): \
                                 use the generated close-key constant"
                            ),
                        ));
                    }
                }
            }
        }
    }
}

/// Every tracked non-test host and backend source under [`HOST_CLOSE_KEY_LITERAL_ROOTS`] (see
/// [`scan_host_close_key_literals`]). The host runtimes are exempt: their key tables also spell
/// W3C physical `code` values (`AndroidKeys.code`), and their close-key constants are generated.
pub fn check_host_close_key_literals(idx: &RepoIndex) -> Vec<Violation> {
    scan_host_sources(idx, HOST_CLOSE_KEY_LITERAL_ROOTS, scan_host_close_key_literals)
}

#[cfg(test)]
mod tests {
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
                fn drain_pointer_capture_requests(&mut self, s: &mut dyn FnMut(PointerCaptureRequest)) { self.app.drain_pointer_capture_requests(s) }
            }
            impl NvApp for DroppingUnconsumedKey {
                fn dispatch_events(&mut self, e: ValidatedEvents<'_>) -> bool { self.surface.dispatch_events(e) }
                fn take_close_request(&mut self) -> bool { self.surface.take_close_request() }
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
        assert_eq!(out.len(), 4, "{out:?}");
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
}
