//! `module-web-auth`: drives a real same-origin browser popup flow through `DirectWebAuthClient` /
//! `WebWebAuth`, verifies a fresh per-attempt CSRF `state` nonce via `extract_query_param`, and
//! validates authorization URLs with `validate_web_auth_request`.

use nativeview_docs::{DemoPanel, try_use_docs_state};

use crate::playgrounds::source::region;

const SIGNIN_ASSET: &str = "assets/docs/media/oauth-signin.html";

// region: demo
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::{FlexAlign, NvModStatus};
use nativeview_app::try_use_direct_host;
use nativeview_reactive::{
    LocalSignal, SharedSignal, create_effect, on_cleanup, use_shared_signal,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, FlexWrap};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};
use nativeview_web_auth::{
    DirectWebAuthClient, WebAuthAsyncBackend, WebAuthOutcome, WebAuthRequest, WebAuthResult,
    extract_query_param, validate_web_auth_request,
};

#[derive(Clone, PartialEq, Eq)]
enum AuthStatus {
    SignedOut,
    Waiting,
    SignedIn { code: String, state: String },
    Cancelled,
    Rejected(String),
}

// Demo nonce; production apps should generate >= 128 bits with a CSPRNG for OAuth `state`.
fn next_state_nonce(attempt: u32) -> String {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        let bits = (js_sys::Math::random() * f64::from(u32::MAX)) as u32;
        format!("nv-{attempt}-{bits:08x}")
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    {
        format!("nv-{attempt}-demo")
    }
}

fn signin_request(asset_href: &str, state_nonce: &str) -> WebAuthRequest {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    let (url, scheme) = {
        let win = web_sys::window();
        let origin = win
            .as_ref()
            .and_then(|w| w.location().origin().ok())
            .unwrap_or_else(|| "https://nativeview.org".to_owned());
        let proto = win
            .as_ref()
            .and_then(|w| w.location().protocol().ok())
            .unwrap_or_else(|| "https:".to_owned());
        let scheme = proto.trim_end_matches(':').to_owned();
        let trimmed = asset_href.trim_start_matches('/');
        (format!("{origin}/{trimmed}?state={state_nonce}"), scheme)
    };
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    let (url, scheme) = {
        let trimmed = asset_href.trim_start_matches('/');
        (format!("https://nativeview.org/{trimmed}?state={state_nonce}"), "https".to_owned())
    };
    WebAuthRequest::new(url, scheme).with_ephemeral_session(true)
}

#[component]
pub fn OAuthSignInCard(signin_href: String) -> impl View {
    let status = LocalSignal::new(AuthStatus::SignedOut);
    let active_gen = Arc::new(AtomicU32::new(0));
    let expected_state = LocalSignal::new(String::new());
    let pending_req = LocalSignal::new(None::<u64>);
    let reply = SharedSignal::new(None::<(u32, Result<WebAuthResult, NvModStatus>)>);
    let replied = use_shared_signal(&reply);

    let gen_effect = Arc::clone(&active_gen);
    create_effect(move || {
        let Some((reply_gen, res)) = replied.get() else {
            return;
        };
        if reply_gen != gen_effect.load(Ordering::Acquire) {
            return;
        }
        pending_req.set(None);
        match res {
            Ok(auth) if auth.outcome == WebAuthOutcome::Completed => {
                let cb = auth.callback_url.as_deref().unwrap_or("");
                let code = extract_query_param(cb, "code").unwrap_or_default();
                let state = extract_query_param(cb, "state").unwrap_or_default();
                let expected = expected_state.peek();
                if code.is_empty() || expected.is_empty() || state != expected {
                    status.set(AuthStatus::Rejected("Callback state check failed.".to_owned()));
                } else {
                    status.set(AuthStatus::SignedIn { code, state });
                }
            }
            Ok(_) => status.set(AuthStatus::Cancelled),
            Err(NvModStatus::PermissionDenied) => {
                status.set(AuthStatus::Rejected("Popup blocked by the browser.".to_owned()));
            }
            Err(NvModStatus::Cancelled) => status.set(AuthStatus::Cancelled),
            Err(err) => status.set(AuthStatus::Rejected(format!("Sign-in failed ({err:?})."))),
        }
    });

    let gen_cleanup = Arc::clone(&active_gen);
    on_cleanup(move || {
        gen_cleanup.fetch_add(1, Ordering::AcqRel);
        if let Some(host) = try_use_direct_host()
            && let Some(client) = host.client::<DirectWebAuthClient>()
        {
            if let Some(id) = pending_req.peek() {
                WebAuthAsyncBackend::cancel(&*client, id);
                pending_req.set(None);
            }
            let _ = client.cancel_session();
        }
    });

    let reply_send = reply.clone();
    let gen_send = Arc::clone(&active_gen);
    let start_sign_in = move |()| {
        let Some(host) = try_use_direct_host() else {
            status.set(AuthStatus::Rejected("Web auth is unavailable on this host.".to_owned()));
            return;
        };
        let Some(client) = host.client::<DirectWebAuthClient>() else {
            status.set(AuthStatus::Rejected("Web auth is unavailable on this host.".to_owned()));
            return;
        };
        let next_gen = gen_send.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let nonce = next_state_nonce(next_gen);
        expected_state.set(nonce.clone());
        status.set(AuthStatus::Waiting);
        let req = signin_request(&signin_href, &nonce);
        let sink = reply_send.clone();
        let gen_cb = Arc::clone(&gen_send);
        let req_id = client.authenticate(
            req,
            Box::new(move |res: Result<WebAuthResult, NvModStatus>| {
                if gen_cb.load(Ordering::Acquire) != next_gen {
                    return;
                }
                sink.update_if(|slot| {
                    if slot.as_ref().is_none_or(|prev| prev.0 <= next_gen) {
                        *slot = Some((next_gen, res));
                        true
                    } else {
                        false
                    }
                });
            }),
        );
        if gen_send.load(Ordering::Acquire) == next_gen && matches!(status.peek(), AuthStatus::Waiting) {
            pending_req.set(req_id);
        }
    };

    let gen_cancel = Arc::clone(&active_gen);
    let cancel_sign_in = move |()| {
        gen_cancel.fetch_add(1, Ordering::AcqRel);
        expected_state.set(String::new());
        if let Some(host) = try_use_direct_host()
            && let Some(client) = host.client::<DirectWebAuthClient>()
        {
            if let Some(id) = pending_req.peek() {
                WebAuthAsyncBackend::cancel(&*client, id);
                pending_req.set(None);
            }
            let _ = client.cancel_session();
        }
        status.set(AuthStatus::Cancelled);
    };

    let test_invalid_url = move |()| {
        if matches!(status.peek(), AuthStatus::Waiting) {
            return;
        }
        let bad = WebAuthRequest::new("javascript:alert(1)", "myapp");
        match validate_web_auth_request(&bad) {
            Ok(()) => status.set(AuthStatus::Rejected("Unexpectedly accepted.".to_owned())),
            Err(err) => status.set(AuthStatus::Rejected(format!(
                "Blocked javascript: URL before launch ({err:?})."
            ))),
        }
    };

    view! {
        Node(style: TypedStyle::col().width_px(330.0).max_width_pct(100.0).gap(12.0)) {
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(8.0).flex_wrap(FlexWrap::Wrap)) {
                Button(
                    label: move || match status.get() {
                        AuthStatus::Waiting => "Waiting…",
                        _ => "Sign in",
                    },
                    test_id: "web-auth-start",
                    size: ButtonSize::Sm,
                    disabled: move || matches!(status.get(), AuthStatus::Waiting),
                    on_press: start_sign_in,
                )
                Button(
                    label: "Cancel",
                    test_id: "web-auth-cancel",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    disabled: move || !matches!(status.get(), AuthStatus::Waiting),
                    on_press: cancel_sign_in,
                )
                Button(
                    label: "Test invalid URL",
                    test_id: "web-auth-invalid",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    disabled: move || matches!(status.get(), AuthStatus::Waiting),
                    on_press: test_invalid_url,
                )
            }
            Node(
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .gap(4.0)
                        .padding(12.0)
                        .radius(12.0)
                        .background(t.surface.subtle)
                        .border(1.0, t.border.default)
                },
            ) {
                Text(
                    move || match status.get() {
                        AuthStatus::SignedOut => "Signed out — opens a same-origin approval popup.".to_owned(),
                        AuthStatus::Waiting => "Approve or close the popup window to finish.".to_owned(),
                        AuthStatus::SignedIn { code, state } => {
                            format!("Signed in · code {code} · state {state}")
                        }
                        AuthStatus::Cancelled => "Sign-in cancelled.".to_owned(),
                        AuthStatus::Rejected(msg) => msg,
                    },
                    test_id: "web-auth-status",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || {
                        let t = use_theme();
                        let color = match status.get() {
                            AuthStatus::SignedIn { .. } => t.status.accent.text,
                            AuthStatus::Rejected(_) => t.status.danger.text,
                            _ => t.text.secondary,
                        };
                        TypedStyle::new().font_size(13.0).font_weight(500).color(color)
                    },
                )
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("web_auth.rs"), "demo")
}

#[component]
pub fn ModuleWebAuthDemo() -> impl View {
    let signin_href = try_use_docs_state()
        .map(|docs| docs.with_untracked(|s| s.config.resolve_asset_href(SIGNIN_ASSET)))
        .unwrap_or_else(|| format!("/{SIGNIN_ASSET}"));
    DemoPanel::new("pg-mod-web-auth-root")
        .demo(OAuthSignInCard::new(signin_href))
        .build()
}
