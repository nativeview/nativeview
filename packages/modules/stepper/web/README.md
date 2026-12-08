# `nativeview-stepper-web`

Web DOM and SSR leaf adapter (`StepperWebSystem`) for `nativeview-stepper` (`nv.stepper`).

Standalone nodes render `<div class="nv nv-stepper" role="group">` with two real `<button type="button" data-nv-stepper-op="dec|inc">` children (`−` / `+`), using `WebTableCaps::OWN_TABINDEX`, in-place DOM patching preserving focus, per-button boundary `disabled` state without double-dimming when the control is disabled, RTL-aware `ArrowUp`/`ArrowRight`/`ArrowDown`/`ArrowLeft`/`Home`/`End` keyboard support, light/dark `color-scheme` CSS in `@layer nv-base`, and unclipped `:focus-visible` outlines.
