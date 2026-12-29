//! `module-http`: real browser `fetch()` requests with method, byte cap, and cancellation controls
//! via `BrowserHttpClient`.

use nativeview_docs::{DemoPanel, demo_choice, try_use_docs_state};

use crate::playgrounds::source::region;

#[cfg(feature = "web")]
use nativeview_http_browser::BrowserHttpClient;

const MENU_PATH: &str = "assets/docs/media/roastery-menu.json";
const MISSING_PATH: &str = "assets/docs/media/missing-roast.json";
#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
const MENU_JSON_BYTES: &[u8] = include_bytes!("../../../../assets/media/roastery-menu.json");

#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
fn handle_demo_request(req: &HttpRequest) -> Result<HttpResponse, nativeview_abi::NvModStatus> {
    if req.url.ends_with("missing-roast.json") {
        return Ok(HttpResponse {
            status: 404,
            headers: vec![HttpHeader { name: "content-type".into(), value: "text/plain".into() }],
            body: b"not found".to_vec(),
            final_url: req.url.clone(),
            protocol: nativeview_http::HttpProtocol::Http11,
            metrics: None,
        });
    }
    if req.method == HttpMethod::Head {
        return Ok(HttpResponse {
            status: 200,
            headers: vec![
                HttpHeader { name: "content-type".into(), value: "application/json".into() },
                HttpHeader {
                    name: "content-length".into(),
                    value: MENU_JSON_BYTES.len().to_string(),
                },
            ],
            body: Vec::new(),
            final_url: req.url.clone(),
            protocol: nativeview_http::HttpProtocol::Http11,
            metrics: None,
        });
    }
    if req.max_response_bytes > 0 && (MENU_JSON_BYTES.len() as u32) > req.max_response_bytes {
        return Err(nativeview_abi::NvModStatus::IoError);
    }
    Ok(HttpResponse {
        status: 200,
        headers: vec![HttpHeader { name: "content-type".into(), value: "application/json".into() }],
        body: MENU_JSON_BYTES.to_vec(),
        final_url: req.url.clone(),
        protocol: nativeview_http::HttpProtocol::Http11,
        metrics: None,
    })
}

#[cfg(not(feature = "web"))]
struct DemoFallbackHttpClient;

#[cfg(not(feature = "web"))]
impl HttpAsyncBackend for DemoFallbackHttpClient {
    fn send(&self, req: HttpRequest, on_done: nativeview_http::HttpDoneFn) -> Option<u64> {
        on_done(handle_demo_request(&req));
        None
    }

    fn cancel(&self, _request_id: u64) {}
}

fn demo_http_client() -> Arc<dyn HttpAsyncBackend> {
    #[cfg(feature = "web")]
    {
        let client = Arc::new(BrowserHttpClient::new());
        #[cfg(not(target_arch = "wasm32"))]
        client.mock_driver().set_handler(handle_demo_request);
        client
    }
    #[cfg(not(feature = "web"))]
    {
        Arc::new(DemoFallbackHttpClient)
    }
}

// region: demo
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::{FlexAlign, FlexJustify, NvModStatus};
use nativeview_http::{HttpAsyncBackend, HttpHeader, HttpMethod, HttpRequest, HttpResponse};
use nativeview_reactive::{
    LocalSignal, SharedSignal, create_effect, on_cleanup, use_shared_signal,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, FlexWrap};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RequestPreset {
    MenuGet,
    MenuHead,
    Capped64,
    NotFound,
}

impl RequestPreset {
    const fn action_label(self) -> &'static str {
        match self {
            Self::MenuGet => "Send GET",
            Self::MenuHead => "Send HEAD",
            Self::Capped64 => "Send (64 B cap)",
            Self::NotFound => "Send 404",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum FetchState {
    Idle,
    Loading,
    Done {
        status: u16,
        content_type: String,
        bytes: usize,
        items: Vec<(String, String, u64)>,
    },
    Failed(String),
}

fn build_request(preset: RequestPreset, menu_url: &str, missing_url: &str) -> HttpRequest {
    let mut req = match preset {
        RequestPreset::MenuGet => HttpRequest::get(menu_url),
        RequestPreset::MenuHead => {
            let mut r = HttpRequest::get(menu_url);
            r.method = HttpMethod::Head;
            r
        }
        RequestPreset::Capped64 => {
            let mut r = HttpRequest::get(menu_url);
            r.max_response_bytes = 64;
            r
        }
        RequestPreset::NotFound => HttpRequest::get(missing_url),
    };
    req.headers.push(HttpHeader {
        name: "Accept".into(),
        value: "application/json".into(),
    });
    req.timeout_ms = 5_000;
    req
}

fn json_str_field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\": \"");
    let rest = line.split_once(&needle)?.1;
    Some(rest.split_once('"')?.0)
}

fn json_u64_field(line: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\": ");
    let rest = line.split_once(&needle)?.1;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn parse_lots(body: &[u8]) -> Vec<(String, String, u64)> {
    let Ok(text) = std::str::from_utf8(body) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let name = json_str_field(line, "name")?.to_owned();
            let notes = json_str_field(line, "notes")?.to_owned();
            let price = json_u64_field(line, "price_eur")?;
            Some((name, notes, price))
        })
        .collect()
}

fn describe_failure(preset: RequestPreset, status: NvModStatus) -> String {
    match status {
        NvModStatus::Cancelled => "Request cancelled.".to_owned(),
        NvModStatus::IoError if preset == RequestPreset::Capped64 => {
            "Stopped: response exceeded the 64 B cap.".to_owned()
        }
        NvModStatus::InvalidArg => "Request rejected by validation rules.".to_owned(),
        _ => format!("Request failed ({status:?})."),
    }
}

fn format_response(resp: HttpResponse) -> FetchState {
    let content_type = resp
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("content-type"))
        .map(|h| h.value.split(';').next().unwrap_or(&h.value).trim().to_owned())
        .unwrap_or_else(|| "none".to_owned());
    let bytes = resp.body.len();
    let items = if resp.status == 200 {
        parse_lots(&resp.body)
    } else {
        Vec::new()
    };
    FetchState::Done { status: resp.status, content_type, bytes, items }
}

#[component]
pub fn RoasteryFetcher(
    preset: LocalSignal<RequestPreset>,
    client: Arc<dyn HttpAsyncBackend>,
    menu_url: String,
    missing_url: String,
) -> impl View {
    let state = LocalSignal::new(FetchState::Idle);
    let active_id = LocalSignal::new(None::<u64>);
    let active_gen = Arc::new(AtomicU32::new(0));
    let reply = SharedSignal::new(None::<(u32, RequestPreset, Result<HttpResponse, NvModStatus>)>);
    let replied = use_shared_signal(&reply);
    let menu_url = Arc::new(menu_url);
    let missing_url = Arc::new(missing_url);

    let gen_effect = Arc::clone(&active_gen);
    create_effect(move || {
        let Some((reply_gen, chosen, res)) = replied.get() else {
            return;
        };
        if reply_gen != gen_effect.load(Ordering::Acquire) {
            return;
        }
        active_id.set(None);
        match res {
            Ok(resp) => state.set(format_response(resp)),
            Err(err) => state.set(FetchState::Failed(describe_failure(chosen, err))),
        }
    });

    let client_cleanup = Arc::clone(&client);
    let gen_cleanup = Arc::clone(&active_gen);
    on_cleanup(move || {
        gen_cleanup.fetch_add(1, Ordering::AcqRel);
        if let Some(id) = active_id.peek() {
            client_cleanup.cancel(id);
            active_id.set(None);
        }
    });

    let client_send = Arc::clone(&client);
    let reply_send = reply.clone();
    let gen_send = Arc::clone(&active_gen);
    let send = move |()| {
        if let Some(prev) = active_id.peek() {
            client_send.cancel(prev);
            active_id.set(None);
        }
        let chosen = preset.peek();
        let req = build_request(chosen, &menu_url, &missing_url);
        let next_gen = gen_send.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        state.set(FetchState::Loading);

        let sink = reply_send.clone();
        let gen_cb = Arc::clone(&gen_send);
        let handle = client_send.send(
            req,
            Box::new(move |res| {
                if gen_cb.load(Ordering::Acquire) != next_gen {
                    return;
                }
                sink.update_if(|slot| {
                    if slot.as_ref().is_none_or(|prev| prev.0 <= next_gen) {
                        *slot = Some((next_gen, chosen, res));
                        true
                    } else {
                        false
                    }
                });
            }),
        );
        if gen_send.load(Ordering::Acquire) == next_gen && matches!(state.peek(), FetchState::Loading) {
            active_id.set(handle);
        }
    };

    let client_cancel = Arc::clone(&client);
    let gen_cancel = Arc::clone(&active_gen);
    let cancel = move |()| {
        gen_cancel.fetch_add(1, Ordering::AcqRel);
        if let Some(id) = active_id.peek() {
            client_cancel.cancel(id);
            active_id.set(None);
        }
        state.set(FetchState::Failed("Request cancelled.".to_owned()));
    };

    view! {
        Node(style: TypedStyle::col().width_px(340.0).max_width_pct(100.0).gap(12.0)) {
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(8.0).flex_wrap(FlexWrap::Wrap)) {
                Button(
                    label: move || match state.get() {
                        FetchState::Loading => "Sending…",
                        _ => preset.get().action_label(),
                    },
                    test_id: "http-send",
                    size: ButtonSize::Sm,
                    on_press: send,
                )
                Button(
                    label: "Cancel",
                    test_id: "http-cancel",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    disabled: move || !matches!(state.get(), FetchState::Loading),
                    on_press: cancel,
                )
            }
            Node(
                test_id: "http-result-card",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .gap(8.0)
                        .padding(12.0)
                        .radius(12.0)
                        .background(t.surface.subtle)
                        .border(1.0, t.border.default)
                },
            ) {
                Text(
                    move || match state.get() {
                        FetchState::Idle => "Ready — send a request to inspect status, headers, and body.".to_owned(),
                        FetchState::Loading => "Waiting for server response…".to_owned(),
                        FetchState::Done { status, content_type, bytes, .. } => {
                            format!("HTTP {status} · {bytes} B · {content_type}")
                        }
                        FetchState::Failed(msg) => msg,
                    },
                    test_id: "http-status",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || {
                        let t = use_theme();
                        let color = match state.get() {
                            FetchState::Done { status, .. } if status < 400 => t.status.accent.text,
                            FetchState::Done { .. } | FetchState::Failed(_) => t.status.danger.text,
                            _ => t.text.secondary,
                        };
                        TypedStyle::new().font_size(13.0).font_weight(600).tabular_nums().color(color)
                    },
                )
                if matches!(state.get(), FetchState::Done { ref items, .. } if !items.is_empty()) {
                    Node(test_id: "http-lots", style: TypedStyle::col().gap(6.0)) {
                        {nativeview_view::For::new(
                            move || match state.get() {
                                FetchState::Done { items, .. } => items,
                                _ => Vec::new(),
                            },
                            |(name, _, _)| name.clone(),
                            |row| {
                                view! {
                                    Node(
                                        style: TypedStyle::row()
                                            .align_items(FlexAlign::Center)
                                            .justify_content(FlexJustify::SpaceBetween)
                                            .gap(8.0),
                                    ) {
                                        Node(style: TypedStyle::col().gap(1.0)) {
                                            Text(
                                                move || row.get().0,
                                                style: move || TypedStyle::new().font_size(13.0).font_weight(600).color(use_theme().text.primary),
                                            )
                                            Text(
                                                move || row.get().1,
                                                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary),
                                            )
                                        }
                                        Text(
                                            move || format!("€{}", row.get().2),
                                            style: move || TypedStyle::new().font_size(13.0).font_weight(600).tabular_nums().color(use_theme().text.secondary),
                                        )
                                    }
                                }
                            },
                        )}
                    }
                }
            }
        }
    }
}
// endregion: demo

fn origin_url(asset_href: &str) -> String {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        if let Some(origin) = web_sys::window().and_then(|w| w.location().origin().ok()) {
            let trimmed = asset_href.trim_start_matches('/');
            return format!("{origin}/{trimmed}");
        }
    }
    let trimmed = asset_href.trim_start_matches('/');
    format!("https://nativeview.org/{trimmed}")
}

const PRESETS: [(RequestPreset, &str, &str); 4] = [
    (RequestPreset::MenuGet, "get", "GET 200"),
    (RequestPreset::MenuHead, "head", "HEAD"),
    (RequestPreset::Capped64, "cap", "64 B cap"),
    (RequestPreset::NotFound, "404", "404"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("http.rs"), "demo")
}

#[component]
pub fn ModuleHttpDemo() -> impl View {
    let preset = LocalSignal::new(RequestPreset::MenuGet);
    let (menu_href, missing_href) = try_use_docs_state()
        .map(|docs| {
            docs.with_untracked(|s| {
                (s.config.resolve_asset_href(MENU_PATH), s.config.resolve_asset_href(MISSING_PATH))
            })
        })
        .unwrap_or_else(|| (format!("/{MENU_PATH}"), format!("/{MISSING_PATH}")));
    let menu_url = origin_url(&menu_href);
    let missing_url = origin_url(&missing_href);
    DemoPanel::new("pg-mod-http-root")
        .control(demo_choice(
            "pg-mod-http-preset",
            "Request",
            &PRESETS,
            move || preset.get(),
            move |p| preset.set(p),
        ))
        .demo(RoasteryFetcher::new(preset, demo_http_client(), menu_url, missing_url))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_roastery_menu_lots_without_json_crate() {
        let lots = parse_lots(MENU_JSON_BYTES);
        assert_eq!(lots.len(), 3);
        assert_eq!(lots[0].0, "Ethiopia Worka");
        assert_eq!(lots[0].2, 16);
        assert_eq!(lots[2].0, "Kenya Nyeri");
        assert_eq!(lots[2].2, 17);
    }
}
