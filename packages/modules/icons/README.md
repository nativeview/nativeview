# `nativeview-icons`

Zero-cost Iconify-compatible vector icons for `native-view-engine`, built directly on `nv.svg` (`nv.res.svg_picture`).

- **Static AOT icons (`IconDef`)**: 32-byte `Copy` handle referencing compile-time baked `const SvgPicture` words — zero runtime parsing, zero hashing, zero heap allocation, and dead-code stripped per icon.
- **Zero-alloc binary packs (`NVIP` v1)**: 4-byte word-aligned binary icon packs (`IconPack`, `OwnedIconPack`, `StaticIconPack`) with sorted `Key64` (`xxh64`) O(log N) binary search, alias blob deduplication, SPDX license metadata, and zero JSON/XML dependencies.
- **Dynamic registry (`IconRegistry`)**: resolves static `IconDef`s, zero-alloc `StaticIconPack`s, runtime `OwnedIconPack`s, and lazy `AssetSourceChain` (`asset://icons/<prefix>.nvpack`) packs with `MemoryPressureHub` trimming.
