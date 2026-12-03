# `@nve/web` (`hosts/web-kit`)

Shared browser runtime package for embeddable Native View Engine Web Components (`nve build --target web-pkg`).
Re-exports the single-source binary codecs (`BinWriter`, `BinReader`, `Key64`, `decodeJsValue`, etc.) from `packages/core/host-ts` so multiple NVE component packages share one runtime instance.

## Run the React 19 + Vite 6 Example

1. Build the thin `embed-card` web package (ensuring generated ABI TS files are up to date):

```bash
cargo run --locked -p nve-cli -- codegen abi
cargo run --locked -p nve-cli -- build examples/embed-card --target web-pkg --out target/embed-card-web-pkg
```

2. Install and start the Vite dev server:

```bash
cd hosts/web-kit/example
npm install
npm run dev
```
