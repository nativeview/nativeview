//! Shared HTML/stream helpers for the `nativeview-ssr` integration suites.

#![allow(dead_code)]

use std::time::Instant;

use http_body_util::BodyExt as _;
use nativeview_backend_web::WebBackend;
use nativeview_http_hyper::HttpBody;
use tokio::sync::oneshot;

/// Reports the instant it is dropped, proving cancellation of the task that owns it.
pub struct DropNotifier(pub Option<oneshot::Sender<Instant>>);

impl Drop for DropNotifier {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(Instant::now());
        }
    }
}

pub async fn read_next_chunk(body: &mut HttpBody) -> Option<String> {
    let frame = body.frame().await?.expect("infallible HttpBody frame");
    let data = frame.into_data().expect("data frame");
    Some(String::from_utf8(data.to_vec()).expect("valid utf-8 HTML chunk"))
}

pub async fn collect_all_html(body: HttpBody) -> String {
    let bytes = body.collect().await.expect("collect HttpBody").to_bytes();
    String::from_utf8(bytes.to_vec()).expect("valid utf-8 HTML")
}

/// The app's per-request SSR backend: core tables plus `nativeview-web-html` plugins (`<form>` from
/// `HtmlForm`, semantic tags), matching what the client registers.
pub fn web_backend() -> WebBackend {
    let mut backend = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(backend.table_registry_mut());
    backend
}
