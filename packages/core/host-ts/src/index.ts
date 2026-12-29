/**
 * Zero-dependency NV host runtime: 53-bit-safe XXH64 / `Key64` on `(lo, hi)` u32 halves, the
 * `NvBinValue` codec, and word-table / scene readers. Erasable TypeScript, runnable directly by
 * Node's type stripping and by any bundler.
 */
export * from './codecs.ts';
export * from './runtime/direct_hybrid.ts';
export * from './runtime/direct_wasm.ts';
export * from './runtime/dom_attrs.ts';
export * from './runtime/react_element.ts';
export * from './runtime/handle.ts';
export * from './runtime/service_transport.ts';
export * from './runtime/service_registry.ts';
export * from './runtime/router_transport.ts';
export * from './runtime/napi_transport.ts';
export * from './runtime/wasm_router.ts';
export * from './runtime/event_batch.ts';
export * from './generated/nv_abi.generated.ts';
export * from './generated/nv_box_shadows.generated.ts';
export * from './generated/nv_filter_list.generated.ts';
export * from './generated/nv_mask_image.generated.ts';
export * from './generated/nv_tables.generated.ts';
export * from './generated/scene_facts.generated.ts';
export * from './scene/box_borders.ts';
export * from './scene/overlay_slab.ts';
export * from './scene/layout.ts';
export * from './scene/reader.ts';
export { SceneError } from './scene/slabs.ts';
export type { SceneErrorKind, SceneSlabs } from './scene/slabs.ts';
export * from './scene/table_reader.ts';
export * from './scene/text_res.ts';
export { utf8ByteLen } from './codec/utf8.ts';
