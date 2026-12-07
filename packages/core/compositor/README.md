# `nativeview-compositor`

Skia-free, `wasm32`-clean local-space retained compositor scene (`CompositorScene`), flat `Copy`
property trees (`PropertyTrees`), chunk arenas (`ChunkArenas`), flat `DisplayList`/`PaintOp`,
and zero-allocation CSS 2.1 Appendix E `ReplaySink` traversal (`replay_scene_into`).

Any 2D renderer backend (Skia, Vello, WGPU, tiny-skia, Impeller, or headless diagnostics) can
consume `CompositorScene` by implementing `ReplaySink` without linking Skia.
