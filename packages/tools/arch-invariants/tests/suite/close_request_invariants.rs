//! `[INV:close-request-single-path]`: an unconsumed `Escape` / `GoBack` closes overlays only
//! through the runtime close request, in `nativeview-ui` components and in every host shell.

use nativeview_arch_invariants::{assert_no_violations, close_request_guard, repo_index};

/// Enforces [INV:close-request-single-path]: `nativeview-ui` components never handle `Escape` /
/// `GoBack` themselves (outside the audited widget-internal key policies); overlays close through
/// the runtime close request and their `onclose`.
#[test]
fn ui_components_close_only_through_the_runtime_close_request() {
    let idx = repo_index();
    for policy in close_request_guard::WIDGET_KEY_POLICY_FILES {
        assert!(idx.read_text(policy).is_some(), "widget key policy file {policy} must exist");
    }
    assert_no_violations(
        "Zero component-level close-key handlers in `packages/framework/ui/src` ([INV:close-request-single-path])",
        &close_request_guard::check_close_request_single_path(idx),
    );
    assert_no_violations(
        "Every app wrapper forwards `take_close_request` ([INV:close-request-single-path])",
        &close_request_guard::check_close_request_forwarding(idx),
    );
}

/// Enforces [INV:close-request-single-path] in `hosts/**` (Rust, Objective-C++, C++, Kotlin,
/// Java, Dart, Swift, TS): a host sends `close` only for a light-dismiss press outcome, never for
/// `Escape` / Back, and derives no close target / modal from overlay flags.
#[test]
fn hosts_close_overlays_only_on_light_dismiss() {
    assert_no_violations(
        "Host `close` sends only behind a light-dismiss outcome ([INV:close-request-single-path])",
        &close_request_guard::check_host_close_sends(repo_index()),
    );
}

/// Enforces [INV:close-request-single-path] in `hosts/**`: no shell spells a close-request key;
/// each uses its generated close-key constants (one list, `nativeview_abi::CLOSE_REQUEST_KEYS`).
#[test]
fn hosts_never_spell_close_keys() {
    assert_no_violations(
        "Close-request keys only through generated constants in host sources ([INV:close-request-single-path])",
        &close_request_guard::check_host_close_key_literals(repo_index()),
    );
}
