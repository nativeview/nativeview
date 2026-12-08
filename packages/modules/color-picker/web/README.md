# `nativeview-color-picker-web`

Web DOM and SSR leaf adapter (`ColorPickerWebSystem`) for `nativeview-color-picker` (`nv.color_picker`).

Standalone nodes render `<input class="nv nv-color-picker" type="color" value="#rrggbb">` with `input` forwarding `ColorPickerEvent::Change`, `change` forwarding `ColorPickerEvent::Commit`, controlled snapback via `enqueue_microtask` / `change`, light and dark `color-scheme` CSS in `@layer nv-base`, and preserved native `:focus-visible` outline.
