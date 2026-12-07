# `examples/fullstack-issues`

Reference end-to-end fullstack application uniting NV's sans-I/O CBOR HTTP RPC stack (`nativeview-rpc`, `nativeview-server`, `nativeview-http-hyper`), data-oriented query/mutation cache (`nativeview-query`, `nativeview-http-web`, `nativeview-query-view`), progressive `<ActionForm<P>>`, and cross-platform `nativeview-ui` components.

## Layout

- [`api/`](./api) (`nativeview-example-issues-api`): pure-Rust `Procedure` contracts (`ListIssues`, `GetIssue`, `ListComments`, `CreateIssue`, `CloseIssue`, `RenameIssue`, `AddComment`), integer-keyed CBOR structs, open `Unknown(u32)` enums for mobile version skew, `FormDecode`, and static `IssueTag` invalidations (`wasm32-unknown-unknown` & `wasm32-wasip2` clean).
- [`client/`](./client) (`nativeview-example-issues-client`): 100% platform-agnostic `nativeview-view` UI (`IssuesApp`, `IssuesWorkspace`) using `use_query`, optimistic `use_action::<CloseIssue>()`, `<ActionForm<CreateIssue>>` / `<ActionForm<RenameIssue>>` / `<ActionForm<AddComment>>`, and `<FormHiddenField>`.
- [`server/`](./server) (`nativeview-example-issues-server`): Hyper HTTP/1.1 / Axum-mountable server with crash-atomic binary persistence (`--data-file <path>` / `ISSUES_DATA_FILE`, reusing `nativeview-engine`'s `NV_STATE` XXH64 envelope + `write_file_atomic`), dual `HttpOnly` Cookie + `Bearer` auth, fail-closed `CsrfPolicy`, opt-in `CorsPolicy` (`NV_ISSUES_CORS_ORIGIN`), progressive `FormRoute`s (`303 See Other` / `422`), and optional static `/pkg/issues/*` WASM bundle serving (`NV_ISSUES_WASM_DIR`).
- [`e2e/run.mjs`](./e2e/run.mjs): zero-dependency Headless Chrome CDP E2E suite verifying live `FetchTransport` edge cases, hydrated `HttpOnly` cookie auth, optimistic close, 0ms local + server `422` validation with draft preservation, cross-origin CORS preflight, and true 0-JS HTML `<form>` `303` fallback.

## Running Locally

```bash
# 1. Build the Web WASM bundle for the Issues app
./hosts/web-shell/build.sh --dev issues

# 2. Run the reference HTTP server serving both 0-JS SSR and the WASM bundle
#    (omit --data-file for an ephemeral seeded in-memory store, or pass --data-file / ISSUES_DATA_FILE for crash-atomic persistence)
NV_ISSUES_WASM_DIR=hosts/web-shell/pkg/issues cargo run --locked -p nativeview-example-issues-server -- --data-file /tmp/nv-issues.nv

# 3. Run the full native + live Headless Chrome CDP E2E suite
cargo test --locked -p nativeview-example-issues-server
node examples/fullstack-issues/e2e/run.mjs
```
