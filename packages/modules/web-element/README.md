# `nativeview-web-element`

Pure-spec capability crate defining the `WebElement` (`nv.web_element`) word table for custom HTML/Web Component tag interop.

## Role & API

- Exposes `WebElement` (`#[derive(NvTable)]`) with validated tag name and attribute list resource (`WebAttrList`).
- Web leaf adapter lives in `web/`.

## Invariants

- Pure specification crate with zero backend or platform dependencies.
- Validates custom element tag names and strips unsafe attribute names.

## Live DOM contract (ADR-019)

- Attributes this table writes are the element's: the core never writes or removes a name the
  `WebElementAttrs` list carries (any case), in the live DOM and in SSR; dropping a name from the
  list hands it back to the core (`slot`, `id`, `tabindex`, ARIA) in the same commit.
- Class tokens the custom element adds itself (e.g. Stencil `hydrated`) survive core class
  changes: on custom elements the core applies its own token diff through `classList`.
- Other host mutations by the component (attributes the core owns, light-DOM children replacing
  the node's own text) are overwritten when the store changes that value. Render component
  content into its shadow root or into children the store does not own.

## Verification

```bash
cargo test -p nativeview-web-element
```
