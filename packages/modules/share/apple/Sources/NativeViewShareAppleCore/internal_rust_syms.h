/* Cargo-only symbol renames keeping static Rust + Swift/ObjC linkage collision-free. */
#ifndef NV_SHARE_APPLE_INTERNAL_RUST_SYMS_H
#define NV_SHARE_APPLE_INTERNAL_RUST_SYMS_H

#ifdef NV_SHARE_APPLE_RUST_BUILD
#define NvMacShareSession NvMacRustShareSession
#define NvIosShareItemSource NvIosRustShareItemSource
#define NvIosShareSession NvIosRustShareSession
#define NvShareAppleState NvShareAppleRustState
#endif

#endif
