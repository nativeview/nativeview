//! `fullstack-docker` starter template: standalone SSR + background worker server with
//! multi-stage `Dockerfile`, `.dockerignore`, `/healthz`, graceful `SIGTERM` shutdown,
//! and `nv` build instructions.

use super::{render_web_index_html, TemplateContext, TemplateFile};

pub(super) fn render(ctx: &TemplateContext) -> Vec<TemplateFile> {
    let name = ctx.name;
    let lib_name = &ctx.lib_name;
    let app_id = &ctx.app_id;
    let sdk_req = &ctx.sdk_req;
    let cache_section = &ctx.cache_section;
    let rust_channel = &ctx.rust_channel;

    let cargo_toml = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"

[lib]
name = "{lib_name}"
crate-type = ["cdylib", "rlib"]

[[bin]]
name = "{name}-server"
path = "src/main.rs"
required-features = ["server"]

[features]
web = ["nativeview/web", "nativeview/web-hydrate", "dep:wasm-bindgen"]
server = [
    "nativeview/ssr",
    "dep:bytes",
    "dep:http",
    "dep:hyper",
    "dep:tokio",
]

[dependencies]
nativeview = {{ version = "{sdk_req}", default-features = false, features = ["core", "ui"] }}
wasm-bindgen = {{ version = "0.2", optional = true }}
bytes = {{ version = "1", optional = true }}
http = {{ version = "1", optional = true }}
hyper = {{ version = "1", default-features = false, features = ["server", "http1"], optional = true }}
tokio = {{ version = "1", features = ["rt-multi-thread", "net", "time", "sync", "macros", "signal"], optional = true }}
"#
    );

    let nv_toml = format!(
        r#"[app]
name = "{name}"
id = "{app_id}"
width = 1200
height = 800

[web]
root = "web"
index = "index.html"
"#
    );

    let lib_rs = format!(
        r#"use nativeview::prelude::*;

#[component]
pub fn App() -> impl View {{
    let count = Signal::new(0i32);

    view! {{
        UiProvider {{
            Col(
                nv_style: TypedStyle::col()
                    .width_pct(100.0)
                    .padding(32.0)
                    .gap(16.0),
            ) {{
                Text(
                    "{name}",
                    style: TypedStyle::new().font_size(28.0).font_weight(600),
                )
                Text(
                    "Server-rendered with NativeView SSR and hydrated in the browser.",
                    style: move || {{
                        let theme = use_theme();
                        TypedStyle::new().font_size(15.0).color(theme.text.secondary)
                    }},
                )
                Card(nv_style: TypedStyle::col().padding(20.0).gap(12.0)) {{
                    Text(move || format!("Interactive counter: {{}}", count.get()))
                    Row(nv_style: TypedStyle::row().gap(8.0)) {{
                        Button(
                            test_id: "counter-inc",
                            variant: ButtonVariant::Primary,
                            on_press: move |()| count.update(|n| *n += 1),
                        ) {{
                            Text("Increment")
                        }}
                        Button(
                            test_id: "counter-reset",
                            variant: ButtonVariant::Outline,
                            on_press: move |()| count.set(0),
                        ) {{
                            Text("Reset")
                        }}
                    }}
                }}
            }}
        }}
    }}
}}

#[cfg(all(feature = "web", target_arch = "wasm32"))]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn web_main() {{
    if nativeview::backends::web_runtime::hydrate_reactive_app_with(
        App::new,
        "nv-root",
        nativeview::web::register_default_web_systems,
    )
    .is_err()
    {{
        let _ = nativeview::backends::web_runtime::mount_reactive_app_with(
            App::new,
            "nv-root",
            nativeview::web::register_default_web_systems,
        );
    }}
}}
"#
    );

    let main_rs = format!(
        r##"use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{{AtomicBool, AtomicU64, Ordering}};
use core::time::Duration;
use std::path::{{Path, PathBuf}};
use std::sync::Arc;

use bytes::Bytes;
use http::header::{{CACHE_CONTROL, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS}};
use http::{{Method, Request, Response, StatusCode}};
use hyper::body::Body;
use nativeview::http_hyper::{{serve_service_with_shutdown, RequestBody}};
use nativeview::ssr::{{render_reactive_to_string, SsrPageOptions}};
use tokio::net::TcpListener;
use tokio::sync::watch;

type ResponseFuture = Pin<Box<dyn Future<Output = Result<Response<RequestBody>, Infallible>> + Send>>;

struct WorkerState {{
    shutting_down: AtomicBool,
    ticks: AtomicU64,
}}

impl WorkerState {{
    fn new() -> Self {{
        Self {{
            shutting_down: AtomicBool::new(false),
            ticks: AtomicU64::new(0),
        }}
    }}
}}

#[derive(Clone)]
struct AppService {{
    state: Arc<WorkerState>,
    web_dir: Option<PathBuf>,
}}

impl AppService {{
    fn response(status: StatusCode, content_type: &'static str, body: impl Into<Bytes>) -> Response<RequestBody> {{
        match Response::builder()
            .status(status)
            .header(CONTENT_TYPE, content_type)
            .header(X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(CACHE_CONTROL, "no-store")
            .body(RequestBody::full(body.into()))
        {{
            Ok(resp) => resp,
            Err(_) => Response::new(RequestBody::full(Bytes::from_static(b"internal error"))),
        }}
    }}

    fn handle_healthz(&self) -> Response<RequestBody> {{
        let ticks = self.state.ticks.load(Ordering::Relaxed);
        if self.state.shutting_down.load(Ordering::Acquire) {{
            let payload = format!(r#"{{{{"status":"draining","worker_ticks":{{ticks}}}}}}"#);
            return Self::response(StatusCode::SERVICE_UNAVAILABLE, "application/json", payload);
        }}
        let payload = format!(r#"{{{{"status":"ok","worker_ticks":{{ticks}}}}}}"#);
        Self::response(StatusCode::OK, "application/json", payload)
    }}

    fn handle_ssr_index(&self) -> Response<RequestBody> {{
        let mut page = SsrPageOptions::new("{name}", nativeview::web::default_web_backend);
        if self.web_dir.is_some() {{
            page = page.with_body_scripts(
                r#"<script type="module">import init from "/pkg/{lib_name}.js"; init();</script>"#,
            );
        }}
        match render_reactive_to_string(&page, {lib_name}::App::new) {{
            Ok(html) => Self::response(StatusCode::OK, "text/html; charset=utf-8", html),
            Err(err) => Self::response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "text/plain; charset=utf-8",
                format!("SSR render failed: {{err}}"),
            ),
        }}
    }}

    fn handle_pkg_asset(&self, req_path: &str) -> Response<RequestBody> {{
        let Some(root) = &self.web_dir else {{
            return Self::response(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", "not found");
        }};
        let Some(rel) = req_path.strip_prefix("/pkg/") else {{
            return Self::response(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", "not found");
        }};
        if rel.is_empty() || rel.contains("..") || rel.contains('\\') {{
            return Self::response(StatusCode::BAD_REQUEST, "text/plain; charset=utf-8", "invalid asset path");
        }}
        let candidate = root.join(rel);
        let Ok(canonical_root) = std::fs::canonicalize(root) else {{
            return Self::response(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", "not found");
        }};
        let Ok(canonical_file) = std::fs::canonicalize(&candidate) else {{
            return Self::response(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", "not found");
        }};
        if !canonical_file.starts_with(&canonical_root) {{
            return Self::response(StatusCode::FORBIDDEN, "text/plain; charset=utf-8", "forbidden");
        }}
        match std::fs::read(&canonical_file) {{
            Ok(bytes) => Self::response(StatusCode::OK, content_type_for(&canonical_file), bytes),
            Err(_) => Self::response(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", "not found"),
        }}
    }}
}}

fn content_type_for(path: &Path) -> &'static str {{
    match path.extension().and_then(|ext| ext.to_str()) {{
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }}
}}

impl<B> hyper::service::Service<Request<B>> for AppService
where
    B: Body<Data = Bytes> + Unpin + Send + 'static,
    B::Error: core::fmt::Display,
{{
    type Response = Response<RequestBody>;
    type Error = Infallible;
    type Future = ResponseFuture;

    fn call(&self, req: Request<B>) -> Self::Future {{
        let resp = match (req.method(), req.uri().path()) {{
            (&Method::GET, "/healthz") => self.handle_healthz(),
            (&Method::GET, "/") => self.handle_ssr_index(),
            (&Method::GET, path) if path.starts_with("/pkg/") => self.handle_pkg_asset(path),
            _ => Self::response(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", "not found"),
        }};
        Box::pin(async move {{ Ok(resp) }})
    }}
}}

async fn run_background_worker(state: Arc<WorkerState>, mut shutdown_rx: watch::Receiver<bool>) {{
    let mut interval = tokio::time::interval(Duration::from_secs(15));
    loop {{
        tokio::select! {{
            _ = interval.tick() => {{
                state.ticks.fetch_add(1, Ordering::Relaxed);
            }}
            changed = shutdown_rx.changed() => {{
                if changed.is_err() || *shutdown_rx.borrow() {{
                    break;
                }}
            }}
        }}
    }}
}}

async fn wait_for_shutdown_signal() {{
    #[cfg(unix)]
    {{
        let sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate());
        match sigterm {{
            Ok(mut stream) => {{
                tokio::select! {{
                    _ = tokio::signal::ctrl_c() => {{}}
                    _ = stream.recv() => {{}}
                }}
            }}
            Err(_) => {{
                let _ = tokio::signal::ctrl_c().await;
            }}
        }}
    }}
    #[cfg(not(unix))]
    {{
        let _ = tokio::signal::ctrl_c().await;
    }}
}}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {{
    let bind_addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_owned());
    let web_dir = std::env::var("NV_WEB_DIR")
        .ok()
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());

    let state = Arc::new(WorkerState::new());
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let worker_handle = tokio::spawn(run_background_worker(Arc::clone(&state), shutdown_rx));

    let listener = TcpListener::bind(&bind_addr).await?;
    let local_addr = listener.local_addr()?;
    println!("{name}-server listening on http://{{local_addr}}");

    let service = AppService {{
        state: Arc::clone(&state),
        web_dir,
    }};

    let shutdown_state = Arc::clone(&state);
    let shutdown_signal = async move {{
        wait_for_shutdown_signal().await;
        shutdown_state.shutting_down.store(true, Ordering::Release);
        let _ = shutdown_tx.send(true);
    }};

    serve_service_with_shutdown(listener, service, shutdown_signal).await?;
    let _ = worker_handle.await;
    Ok(())
}}
"##
    );

    let dockerfile = format!(
        r#"# syntax=docker/dockerfile:1.7

FROM rust:{rust_channel}-bookworm AS web-builder
WORKDIR /app
RUN rustup target add wasm32-unknown-unknown \
    && cargo install --locked nativeview-cli
COPY . .
RUN nv build --target web --release

FROM rust:{rust_channel}-bookworm AS server-builder
WORKDIR /app
COPY . .
RUN cargo build --release --bin {name}-server --features server

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --uid 10001 app

WORKDIR /srv/app
COPY --from=server-builder /app/target/release/{name}-server /usr/local/bin/{name}-server
COPY --from=web-builder /app/dist/web/pkg /srv/app/pkg

ENV BIND_ADDR=0.0.0.0:8080
ENV NV_WEB_DIR=/srv/app/pkg
EXPOSE 8080
STOPSIGNAL SIGTERM

HEALTHCHECK --interval=15s --timeout=3s --start-period=5s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8080/healthz || exit 1

USER app
ENTRYPOINT ["/usr/local/bin/{name}-server"]
"#
    );

    let dockerignore = r#"target/
dist/
.git/
.gitignore
*.log
.DS_Store
"#
    .to_owned();

    let readme = format!(
        r#"# {name}

Fullstack SSR and background worker starter scaffolded via `nv new app {name} --template fullstack-docker`.

Includes:
- Shared reactive `App` rendered on the server with `nativeview::ssr` and hydrated in the browser
- Background Tokio worker coordinated over `watch::channel`
- `GET /healthz` readiness endpoint returning `200` while healthy and `503` while draining
- Graceful `SIGTERM` and `SIGINT` shutdown via `serve_service_with_shutdown`
- Multi-stage `Dockerfile` and `.dockerignore`

## Build and Run Locally

```bash
# Build browser hydration bundle
nv build --target web --release

# Start SSR + background worker server
NV_WEB_DIR=dist/web/pkg cargo run --features server

# Check readiness
curl -i http://127.0.0.1:8080/healthz
```

## Build Container Image

```bash
docker build -t {name}:local .
docker run --rm -p 8080:8080 {name}:local
```
{cache_section}"#
    );

    vec![
        TemplateFile {
            rel_path: "Cargo.toml",
            contents: cargo_toml,
        },
        TemplateFile {
            rel_path: "nativeview.toml",
            contents: nv_toml,
        },
        TemplateFile {
            rel_path: "src/lib.rs",
            contents: lib_rs,
        },
        TemplateFile {
            rel_path: "src/main.rs",
            contents: main_rs,
        },
        TemplateFile {
            rel_path: "web/index.html",
            contents: render_web_index_html(ctx),
        },
        TemplateFile {
            rel_path: "Dockerfile",
            contents: dockerfile,
        },
        TemplateFile {
            rel_path: ".dockerignore",
            contents: dockerignore,
        },
        TemplateFile {
            rel_path: "README.md",
            contents: readme,
        },
    ]
}
