# `nativeview-http` v2 — Full Platform Networking, Streaming & Background Transfers

> **Status:** Phases 0–4 core shipped (Web, Apple 5-OS, Android, Linux, opt-in Windows WinHTTP); Phase 5 & Windows live verification open in `docs/BACKLOG.md` ([ADR-021](../architecture.md#adr-021-dual-transport-nativeview-http-v2-os-native-leaves--streaming--background-transfers))
> **Scope:** `packages/modules/http` (Rust core + Apple / Android / Windows / Linux / Web / Dart / C++ leaves)

---

## 1. Problem & Current State

`nativeview-http` v1 ([`packages/modules/http/src/spec.rs`](../../packages/modules/http/src/spec.rs)) exposes a single Direct-FFI method:

```rust
async fn send(&self, req: HttpRequest) -> Result<HttpResponse, NvModStatus>;
```

- **Native targets** run a custom synchronous HTTP/1.1 + `rustls` client ([`src/client.rs`](../../packages/modules/http/src/client.rs)) on a bounded worker pool (`DirectHttpEngine`). It enforces SSRF CIDR blocking, DNS-rebinding protection, per-hop redirect validation, sensitive header stripping, and bounded decompression (`16 MiB` cap), and integrates with `http::devtools`.
- **Web** ([`js/web.ts`](../../packages/modules/http/js/web.ts)) bridges to `fetch()` via WASM imports and buffers the full `res.arrayBuffer()` into WASM linear memory.

### What v1 Cannot Do

1. **Streaming**: No incremental response reading (`SSE`, `NDJSON`, AI token streams, media segments), no streaming request bodies, no multipart file streaming without RAM buffering, and no upload/download progress.
2. **Background & Resumable Transfers**: No out-of-process downloads/uploads that survive iOS/Android app suspension or termination, no OS relaunch re-attachment, no `Range`/`If-Range`/`ETag` pause & resume, and no `keepalive`/`sendBeacon` page-unload delivery.
3. **Modern Transport & Pooling**: No connection pooling or keep-alive (fresh TCP + TLS handshake per request), no HTTP/2 multiplexing, no HTTP/3 (QUIC), and no Happy Eyeballs.
4. **OS Network Policy & Enterprise Integration**: No system/PAC proxies, no MDM/OS trust-store mTLS client certificates, no `waitsForConnectivity` / Low Data Mode / cellular-expensive constraints, no RFC 9111 HTTP disk cache, no persistent/WebView-shared cookie jar, and no per-phase transaction timing metrics.

---

## 2. Core Architectural Decision: Dual-Transport Factorization

A pure-Rust socket stack (`TcpStream` + `rustls`, or `hyper` + `quinn`) **cannot** provide 100% platform API coverage:

- **iOS/macOS background transfers** only survive suspension/termination when delegated to `URLSessionConfiguration.background(withIdentifier:)`, which runs in the OS `nsurlsessiond` daemon and wakes the app via `handleEventsForBackgroundURLSession`.
- **Android background transfers** require `WorkManager` / `DownloadManager` / foreground transfer services for Doze-mode, battery-saver, and network-constraint compliance.
- **Enterprise/OS policies** (PAC scripts, MDM roots, Keychain/KeyStore/CertStore mTLS private keys that cannot be exported to userland, split-tunnel VPNs, Low Data Mode, `URLCache`/`WebView` cookie sharing) are only accessible through OS networking APIs.

Conversely, OS networking APIs cannot deterministically pin a pre-validated resolved IP address before dialing (needed for strict SSRF and DNS-rebinding defense on untrusted URLs, server-side fetches, and Companion manifest loading).

### Dual-Transport Contract

`nativeview-http` v2 unifies both behind **one Direct-FFI spec** (`impl = "host"` for OS leaves, with an embedded Rust hardened engine):

| Engine | Default For | Backing Stack | Primary Use Cases |
| :--- | :--- | :--- | :--- |
| **`HttpEngine::Platform`** | App / UI clients | OS-native leaves (`URLSession`, `Cronet`/`OkHttp` + `WorkManager`, `WinHTTP` + `BackgroundTransfer`, `libcurl`/pooled Rust on Linux, browser `fetch` + Background Fetch on Web) | Everyday app HTTP, HTTP/2 & HTTP/3, streaming, background transfers, OS proxies, mTLS Keychain/KeyStore, Low Data Mode, `URLCache`/cookies |
| **`HttpEngine::HardenedRust`** | Untrusted URLs, `SsrfPolicy::BlockNonGlobal`, Companion sandbox, headless tests | Upgraded Rust `HttpClient` (pooled HTTP/1.1 + HTTP/2, `rustls`, strict DNS-once + IP-pinning + per-hop SSRF) | Server-side/SSR fetches, untrusted user URLs, deterministic SSRF/DNS-rebinding enforcement |

- Any request specifying `SsrfPolicy::BlockNonGlobal` or `SsrfPolicy::BlockPrivate` routes to `HttpEngine::HardenedRust` on native targets automatically (or fails with `NvModStatus::Unsupported` if a caller explicitly forces `Platform` + `BlockNonGlobal` on a host that cannot pin resolved IPs).
- On Web, browser security policies (`CORS`, `credentials`, `mode`, mixed-content, `referrerPolicy`) apply natively; `HardenedRust` is unavailable in browser WASM (`HttpCapabilities::hardened_ssrf = false`).

---

## 3. Composable Primitive Surface (`HttpSpec` v2)

To stay within `[INV:max-650-lines]` and `[INV:spec-docs-language-neutral]`, `packages/modules/http/src/spec.rs` splits into `src/schema/{enums.rs, records.rs, service.rs}` (matching `packages/modules/camera`).

### 3.1 Capabilities Discovery

```rust
fn capabilities(&self) -> Result<HttpCapabilities, NvModStatus>;
```

`HttpCapabilities` is a flat struct of `bool` flags so callers and cross-platform tests probe real host support without guessing:

- `http2`, `http3`
- `streaming_response`, `streaming_request`, `multipart_file_stream`
- `background_download`, `background_upload`, `pause_resume`
- `cert_pinning`, `mtls_os_keystore`, `system_proxy`, `auth_challenges`
- `http_cache`, `cookie_jar`, `webview_cookie_sync`
- `transaction_metrics`, `keepalive_beacon`, `hardened_ssrf`

### 3.2 Sessions & Policy Configuration

A default session (`session_id = 0`) exists out of the box with sensible platform defaults. Callers can create isolated sessions for distinct auth realms, cert-pinning sets, cookie jars, caches, or background identifiers:

```rust
fn create_session(&self, config: HttpSessionConfig) -> Result<u64, NvModStatus>;
fn close_session(&self, session_id: u64) -> Result<(), NvModStatus>;
```

`HttpSessionConfig` fields:

- **`engine`**: `Platform` | `HardenedRust`
- **`ssrf_policy`**: `AllowAll` (default for `Platform`) | `BlockNonGlobal` | `BlockPrivate`
- **`scheme_policy`**: `HttpsOnly` | `HttpAndHttps`
- **`tls`**:
  - `min_version` / `max_version` (`Tls12` | `Tls13`)
  - `spki_sha256_pins: Vec<HostPin>` (host + set of base64/raw 32-byte SPKI SHA-256 hashes + `include_subdomains`)
  - `extra_ca_pem: Vec<Vec<u8>>`
  - `client_identity: Option<ClientIdentity>` (`OsKeystoreAlias(String)` | `Pkcs12 { data, passphrase }` | `Pem { cert, key }`)
- **`proxy`**: `System` (default; respects OS HTTP/SOCKS/PAC) | `Direct` | `Manual { url, username, password, bypass_hosts }`
- **`cache`**:
  - `policy`: `UseProtocol` | `ReloadIgnoringCache` | `ReturnCacheElseLoad` | `ReturnCacheDontLoad` | `NoStore`
  - `memory_capacity_bytes: u64`, `disk_capacity_bytes: u64`, `disk_path: Option<String>`
- **`cookies`**:
  - `mode`: `None` | `Ephemeral` | `Persistent(String)` | `SharedWithWebView`
- **`constraints`**:
  - `allows_cellular: bool` (default `true`)
  - `allows_expensive: bool` (default `true`)
  - `allows_constrained: bool` (default `true`; maps to iOS Low Data Mode)
  - `waits_for_connectivity: bool` (default `false`)
- **`redirect_policy`**: `Follow { max_hops: u32 }` | `Manual`
- **`default_headers`**: `Vec<HttpHeader>`, `user_agent: Option<String>`
- **`trace_propagation`**: `None` | `W3cTraceContext` (`traceparent` / `baggage`)
- **`background_session_id`**: `Option<String>` (maps to Apple `URLSessionConfiguration.background(withIdentifier:)` and Android `WorkManager` unique tag prefix)

### 3.3 Request Body Sources (Zero-RAM-Buffering)

All request/upload APIs share one `HttpBodySource`:

- `Empty`
- `Bytes(Vec<u8>)` — small in-memory payloads
- `File { path: String, offset: u64, length: Option<u64> }` — streamed directly from disk by OS/Rust without loading into RAM
- `Multipart { boundary: Option<String>, parts: Vec<MultipartPart> }` — each part has `name`, optional `filename`, optional `content_type`, headers, and `Bytes` or `File` source; assembled lazily on the fly
- `Stream` — caller pushes chunks via `write_stream_chunk(stream_id, bytes, eof)`

### 3.4 Foreground Operations

1. **Buffered request** (fast path for small RPC/JSON responses):
   ```rust
   async fn send(&self, session_id: u64, req: HttpRequest) -> Result<HttpResponse, NvModStatus>;
   ```
   - `HttpRequest` extends v1 with `custom_method: Option<String>` (for `OPTIONS`, WebDAV `PROPFIND`/`REPORT`, etc.), `body: HttpBodySource`, `connect_timeout_ms`, `read_timeout_ms`, `redirect_policy_override`, `cache_policy_override`, `web_options: Option<WebFetchOptions>` (`credentials`, `mode`, `referrer_policy`, `integrity`, `priority`, `keepalive`).
   - `HttpResponse` adds `protocol: HttpProtocol` (`Http10` | `Http11` | `Http2` | `Http3` | `Unknown`) and `metrics: Option<HttpTransactionMetrics>`.

2. **Streaming request/response** (bounded memory, credit-based backpressure):
   ```rust
   fn open_stream(&self, session_id: u64, req: HttpRequest, initial_read_credits: u32) -> Result<u64, NvModStatus>;
   fn grant_read_credits(&self, stream_id: u64, additional_bytes: u32) -> Result<(), NvModStatus>;
   async fn write_stream_chunk(&self, stream_id: u64, data: Vec<u8>, eof: bool) -> Result<(), NvModStatus>;
   fn cancel_stream(&self, stream_id: u64) -> Result<(), NvModStatus>;
   ```
   - **Backpressure invariant**: The host never delivers more unread response bytes via `on_stream_chunk` than the caller's remaining `read_credits`. When credits reach `0`, the host pauses reading from the OS stream (`URLSession` suspend / `ReadableStreamDefaultReader` backpressure / socket stop-reading) until `grant_read_credits` refills the window. This guarantees bounded RAM even when downloading gigabytes over a fast link.
   - **SSE (`EventSource`) & NDJSON**: Built as pure, zero-duplication Rust stream adapters in `nativeview-http` on top of `open_stream` (parsing `data:`/`event:`/`id:`/`retry:`, automatic `Last-Event-ID` reconnect with backoff) rather than re-implementing SSE parsers in 6 languages.

   - **Time limits**: `timeout_ms` is a total limit on every platform. Left at `0`, a buffered request gets `DEFAULT_TIMEOUT_MS`; a stream limits only the wait for the response head, because an event stream may stay open and silent; a file transfer has no total limit but fails after `TRANSFER_IDLE_TIMEOUT_MS` without progress. A pushed request body is not timed; the wait for the response starts when it ends. `read_timeout_ms` limits each wait for more bytes. In browsers a stalled upload is bounded only by `timeout_ms`, because `fetch` reports no upload progress.

3. **Lifecycle-safe fire-and-forget**:
   ```rust
   fn send_beacon(&self, session_id: u64, req: HttpRequest) -> Result<bool, NvModStatus>;
   ```
   - Web: `fetch(..., { keepalive: true })` (or `navigator.sendBeacon` when header-free POST).
   - Native: best-effort short background-eligible upload task that continues briefly after app backgrounding.

### 3.5 File & Background Transfers (Resumable, Out-of-Process)

```rust
fn start_download(&self, session_id: u64, req: DownloadRequest) -> Result<String, NvModStatus>;
fn start_upload(&self, session_id: u64, req: UploadRequest) -> Result<String, NvModStatus>;
async fn pause_transfer(&self, transfer_id: String) -> Result<Option<Vec<u8>>, NvModStatus>;
fn resume_transfer(&self, session_id: u64, req: ResumeTransferRequest) -> Result<String, NvModStatus>;
fn cancel_transfer(&self, transfer_id: String) -> Result<(), NvModStatus>;
fn list_transfers(&self, session_id: u64) -> Result<Vec<TransferInfo>, NvModStatus>;
fn ack_background_session(&self, background_session_id: String) -> Result<(), NvModStatus>;
```

- **`TransferId`**: Caller-supplied or generated stable string ID so transfers survive process restarts and can be matched after relaunch.
- **`TransferMode`**:
  - `Foreground` — runs in-process, streams directly to/from disk (zero FFI byte copies).
  - `Background(BackgroundTransferOptions)` — delegates to the OS background transfer daemon:
    - `discretionary: bool` (OS schedules on Wi-Fi + power)
    - `earliest_begin_unix_ms: Option<i64>`
    - `requires_unmetered: bool` (Wi-Fi / non-metered)
    - `requires_charging: bool`
    - `notification_title: Option<String>` (Android foreground service / DownloadManager notification, Web Background Fetch UI title)
- **`DownloadRequest`**:
  - `url`, `method`, `headers`, `dest_path` (temp file + atomic rename on completion)
  - `conflict_policy`: `Overwrite` | `FailIfExists`
  - `expected_sha256: Option<Vec<u8>>` (verified before atomic rename; mismatch fails with `NvModStatus::Codec` / `IntegrityMismatch`)
  - `mode: TransferMode`, `constraints: Option<NetworkConstraints>`
- **Pause & Resume** (downloads only; pausing an upload fails with `Unsupported`):
  - `pause_transfer` returns an opaque `resume_token: Vec<u8>` when resumable:
    - **Apple**: `URLSessionDownloadTask.cancel(byProducingResumeData:)` plist bytes.
    - **Android**: the same facts in the generated wire codec, with only the strong validator; without one the download starts over. A partial file that is already complete is verified and moved without a request.
    - **Windows / Linux / Rust**: CBOR-encoded `{ url, etag, last_modified, bytes_written, temp_path }`, resumed with `Range: bytes=<n>-` + `If-Range: <etag-or-date>` (falling back to full restart if server replies `200` instead of `206`).
- **App-Relaunch Re-attachment**:
  - On cold launch (or OS background wakeup), the app queries `list_transfers(session_id)` to observe transfers that finished, failed, or are still active while the app was dead.
  - Once the app has persisted completion state, it calls `ack_background_session(background_session_id)` so Apple's `handleEventsForBackgroundURLSession` completion handler is invoked cleanly.

### 3.6 Cache, Cookies & Auth Challenges

```rust
fn clear_cache(&self, session_id: u64) -> Result<(), NvModStatus>;
fn get_cookies(&self, session_id: u64, url: String) -> Result<Vec<HttpCookie>, NvModStatus>;
fn set_cookie(&self, session_id: u64, url: String, cookie: HttpCookie) -> Result<(), NvModStatus>;
fn clear_cookies(&self, session_id: u64) -> Result<(), NvModStatus>;
fn respond_auth_challenge(&self, challenge_id: u64, decision: AuthChallengeDecision) -> Result<(), NvModStatus>;
```

### 3.7 Push Events (`#[event]`)

All asynchronous streaming, progress, and background lifecycle updates arrive over generated `#[event]` push channels:

- `#[event] fn response_head(&self, stream_id: u64, head: HttpResponseHead);`
- `#[event] fn stream_chunk(&self, stream_id: u64, chunk: Vec<u8>, eof: bool);`
- `#[event] fn stream_closed(&self, stream_id: u64, status: NvModStatus, metrics: Option<HttpTransactionMetrics>);`
- `#[event] fn transfer_progress(&self, progress: TransferProgress);` — throttled by `HTTP_POLICY::PROGRESS_MIN_INTERVAL_MS` (`100 ms`) or `PROGRESS_MIN_BYTES_DELTA` (`64 KiB`) so progress events never saturate FFI.
- `#[event] fn transfer_state(&self, event: TransferStateEvent);` (`Queued`, `WaitingForConnectivity`, `Running`, `Paused`, `Completed`, `Failed`, `Cancelled`).
- `#[event] fn auth_challenge(&self, challenge: AuthChallenge);` (`Basic`, `Digest`, `Negotiate`, `Ntlm`, `Proxy`, `ClientCert`).

### 3.8 Observability (`HttpTransactionMetrics`)

Every completed request, stream, or transfer optionally populates `HttpTransactionMetrics` (and feeds `http::devtools` automatically when `feature = "devtools"` is enabled):

- `dns_ms`, `connect_ms`, `tls_ms`, `request_send_ms`, `ttfb_ms`, `response_read_ms`, `total_ms`
- `protocol`: `Http10` | `Http11` | `Http2` | `Http3` | `Unknown`
- `reused_connection: bool`, `proxy_used: bool`, `from_cache: bool`
- `request_wire_bytes: u64`, `response_wire_bytes: u64`, `response_decoded_bytes: u64`
- `remote_ip: Option<String>`

---

## 4. Per-Platform Leaf Mapping

Every leaf follows `[INV:os-module-single-source]` (one core per OS) and `[INV:module-foreign-leaf-thin]` (shared framing, SSE, multipart boundary assembly, resume-journal codec, SPKI pin validation helpers, and DevTools recording live in Rust; foreign leaves hold thin OS API bindings only).

| Capability | Apple (macOS / iOS / tvOS / watchOS / visionOS) | Android | Windows | Linux | Web (Browser / WASM) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Primary Engine** | `URLSession` (`NSURLSession` + `URLSessionDelegate`) | `OkHttp` | `WinHTTP` (`WinHttpOpen` async) as the transport of the Rust client, one exchange per hop (`native` feature) | Rust pooled HTTP/1.1+2+3 (`hyper`/`h3`) or `libcurl` | `fetch()` + `ReadableStream` |
| **HTTP/2 & HTTP/3** | Native (`URLSession`, QUIC automatic) | Native (`OkHttp` h2; `Cronet` h2+h3) | Native (`WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL` h2+h3; no h3 with pins or extra CAs, HTTP/1.1 for pushed bodies) | Native (Rust/libcurl) | Browser-managed (h2+h3) |
| **Streaming Response** | `URLSessionDataDelegate.didReceive(_:data:)` + `suspend()`/`resume()` credit gate | OkHttp `ResponseBody.source()` / Cronet `UrlRequest.read()` credit-gated | `WinHttpQueryDataAvailable` + `WinHttpReadData` credit-gated | Async chunked reader credit-gated | `response.body.getReader()` pull-driven by credits |
| **Streaming / Multipart Upload** | `URLSessionTaskDelegate.needNewBodyStream` / `uploadTask(with:fromFile:)` | OkHttp `RequestBody.writeTo(BufferedSink)` streaming file slices | `WinHttpWriteData` async streaming | Async file/multipart stream | `ReadableStream` upload (when supported) / `FormData` + `Blob`/`File` |
| **Background Download / Upload** | `URLSessionConfiguration.background(withIdentifier:)` + `handleEventsForBackgroundURLSession` | `WorkManager` (`CoroutineWorker` + foreground notification + `Constraints`) + a journal whose `received` flag lets a restart finish an interrupted move | WinRT `BackgroundDownloader` / `BackgroundUploader` (MSIX, only for sessions and requests whose settings the service observes) + the Rust journal otherwise | Per-transfer CBOR journal below `$XDG_STATE_HOME`; transfers continue in the next run of the app (also on unpackaged Windows) | Service Worker **Background Fetch API** (`registration.backgroundFetch.fetch`) with foreground fallback |
| **Pause / Resume** | `cancel(byProducingResumeData:)` + `downloadTask(withResumeData:)` | `Range` + `If-Range` / `ETag` resume token | `BackgroundTransfer.Pause()`/`Resume()` or `Range` + `If-Range` | `Range` + `If-Range` / `ETag` resume token | Background Fetch pause/resume or `Range` + OPFS/File System Access |
| **Cert Pinning & mTLS** | `didReceive challenge` (`SecTrustCopyCertificateChain` SPKI + Keychain `SecIdentity`) | OkHttp `CertificatePinner` + `AndroidKeyStore` / PKCS#12 / PEM `KeyManager` | `WINHTTP_CALLBACK_STATUS_SENDING_REQUEST` cert context + Windows Cert Store | `rustls` custom verifier + PEM/PKCS#12 | Not exposed by browser (reported `false` in `HttpCapabilities`) |
| **System Proxy & Constraints** | Automatic + `allowsCellularAccess` / `allowsExpensiveNetworkAccess` / `allowsConstrainedNetworkAccess` / `waitsForConnectivity` | `ProxySelector.getDefault()` + sockets bound to a permitted `Network` + `WorkManager` `NetworkRequest` / `NetworkType.UNMETERED` | `*_proxy` / `no_proxy`, then `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY` | Env (`https_proxy`/`no_proxy`), then `org.freedesktop.portal.ProxyResolver` (GNOME, KDE, PAC) | Browser-managed; exposes `credentials`, `mode`, `referrerPolicy`, `integrity`, `priority` |
| **Cache & Cookies** | `URLCache` + `HTTPCookieStorage` (shared with `WKWebView` via `WKHTTPCookieStore`) | RFC 9111 cache over `HttpResponse` (OkHttp's `Cache` has no memory-only mode and withholds `no-cache` entries from `ReturnCache*`) + RFC 6265bis jar or `android.webkit.CookieManager` | Rust RFC 9111 disk cache + cookie jar | Rust RFC 9111 disk cache + cookie jar | Browser HTTP cache + `cache` mode + `credentials` |
| **Timing Metrics** | `URLSessionTaskTransactionMetrics` | OkHttp `EventListener` / Cronet `RequestFinishedInfo` | Per-callback timestamps | Per-phase Rust timestamps | `PerformanceResourceTiming` (where `Timing-Allow-Origin` permits) |
| **Beacon / Unload** | Short background-eligible `URLSessionUploadTask` | In-process best-effort request | Async `WinHTTP` best-effort | Background thread best-effort | `fetch(..., { keepalive: true })` / `navigator.sendBeacon()` |

- **Apple 5-OS parity (`[INV:apple-five-os-manifests]`)**: `Package.swift` declares `.macOS`, `.iOS`, `.tvOS`, `.watchOS`, and `.visionOS`. `URLSession` is available on all five; `handleEventsForBackgroundURLSession` and `allowsConstrainedNetworkAccess` use standard `#if os(...)` / `@available` guards.
- **Flutter / Dart**: Consumes the generated Direct-FFI bindings (`nativeview_http_dart`) backed by the native OS leaf (Apple/Android/Windows/Linux) or Web leaf — zero duplicate HTTP stack in Dart.

---

## 5. Module Boundaries (Universal Factorization)

These capabilities remain **separate orthogonal modules** rather than bloating `nativeview-http`:

- **Realtime (`WebSocket`)**: Separate module (full-duplex framed messages, ping/pong, close codes, reconnect), reusing `nativeview-http`'s `HttpHeader`, `TlsConfig`, and `ProxyConfig` types where applicable. *(SSE / `EventSource` lives in `nativeview-http` because it is plain HTTP streaming.)*
- **Network Reachability (`packages/modules/network`)**: Reactive online/offline, interface type, and metered/constrained signals (`NWPathMonitor`, `ConnectivityManager`, WinRT `NetworkInformation`, `navigator.onLine`).
- **General Background Tasks (`BGTaskScheduler` / `WorkManager` periodic jobs)**: Separate lifecycle module; `nativeview-http` owns only transfer-bound background execution.

---

## 6. Security, Zero-Cost & Invariant Constraints

1. **Zero-copy & steady-state allocation discipline**:
   - File downloads and uploads stream directly between OS socket and disk (`dest_path` / `source.path`); file payloads never cross FFI.
   - Streaming chunks move by ownership/buffer handoff (`DirectWasmHost` / JNI `NewDirectByteBuffer` / Dart external typed data / Rust `Vec<u8>`), credit-gated to bound peak memory.
   - Guard hot paths with `CountingAlloc` tests and latency/throughput Criterion benchmarks.
2. **Single-source policy (`nv_policy!` / `[INV:host-policy-single-source]`)**:
   - Extend `HTTP_POLICY` in `src/policy.rs` with `PROGRESS_MIN_INTERVAL_MS`, `PROGRESS_MIN_BYTES_DELTA`, `DEFAULT_STREAM_READ_CREDITS`, and `MAX_BEACON_BYTES` (`64 KiB`, matching browser `keepalive` spec).
3. **Companion / Guest WASM Sandbox (`[INV:origin-proxy-covers-all-direct-modules]`)**:
   - Update `ORIGIN_POLICY_TABLE` in `packages/framework/guest-wasm`: untrusted guest WASM apps are restricted to `HttpEngine::HardenedRust` (SSRF-protected) for `send`/`open_stream`, cannot pass arbitrary host filesystem `dest_path` / `source.path` outside the app's sandbox directory, and cannot read/clear host-wide cookies or register arbitrary background sessions without capability grants.
4. **Thin foreign leaves (`[INV:module-foreign-leaf-thin]`)**:
   - Keep each OS leaf focused strictly on OS API translation; keep multipart encoding, SSE/NDJSON parsing, `Range`/`If-Range` resume-token serialization, W3C `traceparent` formatting, and DevTools tracing in shared Rust code.

---

## 7. Phased Implementation & Verification Plan

Each phase is independently shippable, tested with live local loopback/TLS test servers and real OS hosts (Chrome CDP, macOS, iOS Simulator, Android Emulator, Windows `samuel-pc`, Linux, Flutter):

- **Phase 0 — Spec v2, Capabilities, Sessions & Rust Streaming Core**:
  - Split `src/spec.rs` into `src/schema/{enums,records,service}.rs`, add `capabilities`, `create_session`/`close_session`, `open_stream`/`grant_read_credits`/`write_stream_chunk`/`cancel_stream`, `HttpBodySource` (incl. streaming `File` + `Multipart`), `HttpTransactionMetrics`, and `send_beacon`.
  - Upgrade Rust `HttpClient` with connection pooling, streaming reader/writer, `Multipart` streaming, `SseStream` / `NdjsonStream` adapters, and `CountingAlloc` + throughput benchmarks.
  - Wire `HttpTransactionMetrics` into `http::devtools`.
- **Phase 1 — Web Leaf v2 (`fetch` Streaming, Multipart, Beacon & Background Fetch)**:
  - Upgrade `js/web.ts` to credit-gated `ReadableStream` responses, `FormData`/`Blob` uploads, `WebFetchOptions` (`credentials`, `mode`, `cache`, `referrerPolicy`, `integrity`, `priority`), `keepalive`/`sendBeacon`, `PerformanceResourceTiming`, and Service Worker Background Fetch API with foreground fallback.
  - Verify live in Chrome CDP (`chrome_wasm.test.mjs`) with real streaming SSE, large downloads, cancellation, and `keepalive`.
- **Phase 2 — Apple OS Leaf (`URLSession` across all 5 Apple OSes)**:
  - Implement `URLSession` host leaf (HTTP/2 + HTTP/3, credit-gated streaming, `uploadTask(with:fromFile:)`, `URLSessionConfiguration.background` + `handleEventsForBackgroundURLSession` + `resumeData` pause/resume, SPKI pinning, Keychain mTLS, `URLCache`, `HTTPCookieStorage`, `URLSessionTaskTransactionMetrics`, `waitsForConnectivity` / Low Data Mode).
  - Verify live on macOS + iOS Simulator (including simulated background suspend/resume + pause/resume download).
- **Phase 3 — Android OS Leaf (`OkHttp` / opt-in `Cronet` + `WorkManager`)**:
  - Implement Android Kotlin leaf with HTTP/2 (+ optional Cronet HTTP/3), credit-gated streaming, `WorkManager` constrained background transfers + foreground progress notification, `Range`/`If-Range` pause/resume, `CertificatePinner`, `AndroidKeyStore` mTLS, `Cache`, `CookieManager`, and `EventListener` metrics.
  - Verify live on Android Emulator (including Flutter Android round-trip).
- **Phase 4 — Windows & Linux Leaves**:
  - Windows (`samuel-pc`): `WinHTTP` async leaf (HTTP/2 + HTTP/3, automatic/PAC proxy, Windows Cert Store mTLS) + WinRT `BackgroundDownloader`/`BackgroundUploader` (and resumable `Range` fallback for unpackaged Win32).
  - Linux: pooled Rust HTTP/2+3 client + persistent resumable transfer journal + system proxy (environment, then the desktop portal) + RFC 9111 disk cache & cookie jar.
- **Phase 5 — Auth Challenges, Cookie/WebView Sync & Full Parity Audit**:
  - Wire `on_auth_challenge` / `respond_auth_challenge`, opt-in `SharedWithWebView` cookie sync (`WKHTTPCookieStore` / `android.webkit.CookieManager`), update colocated 6-language docs (`docs/index.mdx`, `docs/getting-started.mdx`), and run cross-platform conformance + `CountingAlloc` + multi-pass adversarial review.
