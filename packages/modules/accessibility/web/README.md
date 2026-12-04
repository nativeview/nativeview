# `nve-accessibility-web`

Web DOM & SSR `WebTableSystem` leaf adapter for `nve.table_semantics` (`TableSemanticsWebSystem`).

## Key Public API

- `TableSemanticsWebSystem` — implements `WebTableSystem` for `nve_accessibility::TableSemantics`, emitting `aria-rowcount`, `aria-colcount`, `aria-rowindex`, `aria-colindex`, `aria-rowspan`, `aria-colspan`, and `aria-sort` in both SSR (`write_ssr_attrs`) and live DOM (`commit_node` / `remove_node`) with dirty-word gating and zero-alloc stack integer formatting.
- `register_accessibility_web_tables(&mut WebTableRegistry)` / `install_accessibility_web(&mut WebBackend)` — convenience installers.

## Dependency Invariants

- Depends only on `nve-abi`, `nve-accessibility`, `nve-backend-web`, and `nve-store`.
- Never depended on by `packages/core/*` or `packages/backends/*`.

## Verification

```bash
cargo test -p nve-accessibility-web
```
