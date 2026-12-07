# `@nativeview/web` (`hosts/web-kit`)

Shared browser runtime package for embeddable Native View Engine Web Components (`nv build --target web-pkg`).
Re-exports the single-source binary codecs (`BinWriter`, `BinReader`, `Key64`, `decodeJsValue`, etc.) from `packages/core/host-ts` so multiple NV component packages share one runtime instance.

## Run the React 19 + Vite 6 Example

1. Build the thin `embed-card` web package:

```bash
cargo run --locked -p nativeview-cli -- build examples/embed-card --target web-pkg --out target/embed-card-web-pkg
```

2. Install and start the Vite dev server:

```bash
cd hosts/web-kit/example
npm install
npm run dev
```

## Automated Vite Build & Headless Chrome CDP E2E

```bash
node hosts/web-kit/e2e/run.mjs
```

Builds `@nativeview/embed-card` (`--target web-pkg`), runs `tsc --noEmit && vite build`, serves `example/dist/`, and verifies initial mount, host prop sync, outbound `onIncrement`/`onTagSelect` binary events, imperative `resetCount()`, theme/badge updates, and multi-surface isolation in headless Chrome.
