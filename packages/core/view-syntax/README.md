# `nativeview-view-syntax`

Single-sourced canonical `view!` syntax parser, AST, deterministic `AnchorKey` hasher, Tier-1 direct-root allowlist, and string interpolation analyzer shared between `packages/core/view-macros` and `packages/tools/cli/src/view_diff`.

## Design

- **Zero bloat**: Depends only on `nativeview-hash` (zero `syn`, zero `dioxus-*`, works identically on host and `wasm32`).
- **Deterministic `AnchorKey`**: `xxh64(normalized_rel_file \0 ordinal_le \0 static_ast_path_u16_le)` (`0 -> 1`), normalizing Windows `\` separators and stripping leading `./` segments with zero heap allocations.
- **Full `view!` grammar**: Elements & components (`Node`, `LeafNode`, `Text`, `Column`, `Row`, `Button`, path-qualified tags, positional & named args, children blocks), bare string literals, `{ expr }` dynamic expressions, `if` / `if let` / `else if` / `else`, `match`, and `for item in iter [key |x| ...]` loops.
- **Tier-1 allowlist**: `is_direct_root_patchable` identifies direct-root primitives (`Node`, `LeafNode`, `Text`, `Pressable`, `ScrollView`, `Column`, `Row`, plus bare string literals) while routing composite components (`Button`, `Card`, `Dialog`) cleanly to Tier-2.
- **String interpolation analyzer**: Distinguishes static literals (`"hello"`), reactive interpolations, and local eager formatting, and produces ready-to-emit Rust `format!` templates.
