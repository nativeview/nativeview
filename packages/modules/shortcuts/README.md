# `nve-shortcuts`

Standalone opt-in declarative keyboard shortcuts capability module (`packages/modules/shortcuts`).

## Contents

- `Shortcuts` (`nve.shortcuts`, sparse 1-word table) and `ShortcutBindings` (`nve.res.shortcut_bindings` `FlatResource`).
- Zero-allocation priority-scoped `ShortcutRegistry` with modal barriers and text-input/IME suppression.
- `ActiveShortcuts` rule cache for O(active-rules) synchronous `preventDefault()` queries.
- Portable key/modifier vocabulary (`ModFlags`, `PhysicalKeyCode`, `NamedShortcutKey`, `PlatformKeyStyle`, `ShortcutSpec`, `ShortcutInput`).
- Zero dependencies on `packages/core/dioxus` or any backend; web hosts opt into synchronous `preventDefault()` via `nve-shortcuts-web` (`packages/modules/shortcuts/web`).
