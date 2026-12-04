# `nativeview-text-input-web`

Web DOM & SSR leaf adapter (`WebTableSystem`) for the optional `nv.text_input` table.

- **Tag & SSR emission**: resolves `<input>` / `<textarea>` tags, emits HTML attributes (`type`,
  `placeholder`, `value`, `inputmode`, `autocomplete`, `readonly`, `disabled`), and writes escaped
  `<textarea>` content during SSR.
- **Live DOM & hydration**: synchronizes controlled values with echo suppression (`InputSyncTracker`),
  guards CJK/IME composition events (`ImeCompositionGuard`), attaches lazy input/composition/submit
  listeners, and performs 3-way SSR hydration reconciliation.
