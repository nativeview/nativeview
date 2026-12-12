# `nativeview-companion-runtime`

Unified `staticlib` / `rlib` leaf combining `nativeview-runtime` (`nv_runtime_get_interface`) and
`nativeview-companion` (`nv_companion_*`) into one Rust static archive (`libnv_companion_runtime.a`)
so Apple, Windows, and Linux native Companion shells link a single Rust `std` and panic handler
without duplicate-symbol collisions.
