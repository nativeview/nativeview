# `nve-shortcuts-web`

Web adapter for `nve-shortcuts` (`packages/modules/shortcuts/web`).

## Behavior

- Registers `ShortcutsWebSystem` (`WebTableSystem`) to mirror committed `nve.shortcuts` bindings and `nve.res.shortcut_bindings` resources into a shared flat rule cache.
- Registers a pass-through `InputInterceptor<WebKeyContext>` setting `cx.prevent_default = true` when the highest-priority active rule requests synchronous `preventDefault()`.
- Call `install_shortcuts_web(&mut backend)` or `install_shortcuts_web_with_platform(&mut backend, platform)` from your Web shell.
- Keeps `nve-backend-web` completely free of `Shortcuts` coupling.
