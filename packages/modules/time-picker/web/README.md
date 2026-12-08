# `nativeview-time-picker-web`

Web DOM and SSR leaf adapter (`TimePickerWebSystem`) for `nativeview-time-picker` (`nv.time_picker`).

Standalone nodes render `<input class="nv nv-time-picker" data-nv-time-picker="true" type="time">` with ISO `value`/`min`/`max`, `step` in seconds, light/dark `color-scheme` CSS in `@layer nv-base`, preserved native `:focus-visible` outline, and controlled `change` forwarding (`TimePickerEvent::Change`) with microtask + `change` snapback on `wasm32`.
