//! Thin `nv_get_interface` `cdylib` leaf for [`nativeview_docs_site::StageCaptureApp`]
//! (`[INV:app-export-leaf-only]`).
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(nativeview_docs_site::StageCaptureApp);
