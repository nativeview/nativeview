# `nativeview-segmented-control-web`

Web DOM and SSR leaf adapter (`SegmentedControlWebSystem`) for `nativeview-segmented-control` (`nv.segmented_control`).

Standalone nodes render `<div class="nv nv-segmented-control" role="radiogroup">` with `<button type="button" role="radio" aria-checked="true|false" tabindex="0|-1">` segment children, light and dark `color-scheme` CSS in `@layer nv-base`, and controlled pointer + RTL-aware keyboard dispatch (`ArrowLeft`/`ArrowRight`/`Home`/`End`/`Space`/`Enter`) on `wasm32`.
