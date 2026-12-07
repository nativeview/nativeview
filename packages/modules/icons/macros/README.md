# `nativeview-icons-macros`

Zero-cost compile-time icon baking proc-macros for `nativeview-icons`:

- `icon!("lucide:search")` — resolves an icon from a local `.nvpack` at compile time and embeds only that icon's canonical flat `nv.res.svg_picture` `[u32]` words as a `const IconDef` (zero runtime parsing, zero hashing, zero heap allocation, linker dead-code stripped).
- `icon_pack!("assets/icons/lucide.nvpack")` — validates and embeds a 4-byte-aligned `const StaticIconPack` for zero-allocation runtime lookup by string name.

## Build-Time Integration

Both macros emit `include_bytes!`-backed dependency markers so Cargo automatically rebuilds whenever the referenced `.nvpack` file changes.
