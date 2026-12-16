# Paint effects for the Web renderer

Call `register_paint_effects_web(backend.table_registry_mut())` to render paint effects
with a standalone `nativeview_backend_web::WebBackend`. The standard NativeView Web
preset registers these systems during backend construction.
