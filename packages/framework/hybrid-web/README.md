# nativeview-hybrid-web

`wasm32` runtime shared by every generated `export_<module>_web_host!` binding (ADR-018 in
`docs/architecture.md`). An `impl = "host"` hybrid module's browser implementation is a JS object
(`packages/modules/<cap>/web/js/<cap>_host.js`, type-checked against the generated
`Hybrid<Cap>Host`) that Rust reaches through generated `wasm-bindgen` structural externs.

- `status_of` / `message_of`: map a thrown JS value (`{ code }` with a negative `NvModStatus`) to
  the method's error type; `status_object` is the frozen `ModStatus` table handed to the host.
- `settle` / `cancel` / `next_request_id`: the one async token table and completion closure of
  every module.
- `marshal`: validated conversions for arrays, options, numbers and the `f64` slots generated
  per-struct `nv_rd_<struct>` readers fill (structs never cross field by field via `Reflect`).
