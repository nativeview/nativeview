# `nativeview-web-probes`

Browser E2E probe harnesses compiled into `wasm32` test and dev bundles for `hosts/web-shell`.

This crate isolates Chrome CDP probe code from `hosts/web-shell` production sources so production
web bundles do not carry test fixtures or probe-only dependencies.

## Features

- `dev-probes`: host conformance (`StoreWireReplica`), semantic HTML5/hydration, hostile-frame,
  Track 2A DOM behavior, Canvas/Charts parity, native-component, TV D-Pad, and host-service probes.
- `issues-probes`: native `<dialog>`/`[popover]` overlay, close-bridge, `<select>`/container-root
  hydration, and TV D-Pad probes.
