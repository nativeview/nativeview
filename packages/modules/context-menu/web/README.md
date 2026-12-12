# `nativeview-context-menu-web`

Web DOM and SSR adapter for `nativeview-context-menu` (`ContextMenuWebSystem`).

Attaches `data-nv-context-menu` and ARIA attributes to any node without replacing its HTML tag or children, listens for `contextmenu` and touch long-press gestures, and renders a top-layer `popover="manual"` `role="menu"` surface with roving focus (`ArrowUp`, `ArrowDown`, `ArrowRight`, `ArrowLeft`, `Home`, `End`, `Enter`, `Space`, `Escape`), nested submenus, tri-state `menuitemcheckbox` states, `data-destructive` styling, deferred item live updates, and viewport-clamped `(x, y)` positioning.
