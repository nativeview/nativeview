# `nativeview-web-html` Showcase

Standalone Web/WASM and SSR example exercising `nativeview-web-html` and `nativeview-web-html-web` (`register_web_html_systems`):

- Semantic HTML5 elements (`<nav>`, `<dialog>`, `<details>`, `<summary>`, `<table>`, `<thead>`, `<tbody>`, `<tr>`, `<th>`, `<td>`) via `HtmlSemantics` and `SemanticElement`
- Native `<form>` submission delegation (`HtmlForm`, `HtmlFormControl`, `HtmlFormEvent::Submit`) without full-page navigation
- Table cell attributes (`scope="col"`, `colspan="2"`) via `HtmlTableCell`
- Sorted custom `data-*` attributes (`HtmlDataAttrs` and `DataAttrList`)
- Trusted HTML fragments (`RawHtml` / `WebHtml`) with wrapper tag override (`<article>`)
- Declarative Shadow DOM streaming markers (`StreamSlot` and `StreamBoundaryView`)

## Run SSR Verification (Native)

```bash
cargo test --manifest-path packages/modules/web-html/example/Cargo.toml
```

## Run Live Browser Verification (Headless Chrome)

```bash
cargo test --manifest-path packages/modules/web-html/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser --no-run
WASM=$(ls -t packages/modules/web-html/example/target/wasm32-unknown-unknown/debug/deps/wasm_browser-*.wasm | head -n 1)
node scripts/wasm-browser-test-runner.mjs "$WASM"
```

## Build for Browser Dev Server

```bash
wasm-pack build packages/modules/web-html/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/web-html/example/web/` with any static HTTP server and open `index.html`.
