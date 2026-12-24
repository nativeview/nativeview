//! Automatic split-route `render_view(&self)` & `route_renderer()` codegen for [`crate::define_routes!`].

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_emit_views {
    (
        name [ $name:ident ]
        has_any_view [ ]
        arms [ $($arms:tt)* ]
    ) => {};
    (
        name [ $name:ident ]
        has_any_view [ $($any:tt)+ ]
        arms [
            $(
                arm {
                    cfgs [ $(#[cfg($($cfg:tt)*)])* ]
                    variant [ $variant:ident ]
                    split [ $($split:literal)? ]
                    view [ $($view:tt)* ]
                    struct_fields [ $( { $( $(#[$fattr:meta])* $f:ident : $ty:ty ),* $(,)? } )? ]
                }
            )*
        ]
    ) => {
        impl $name {
            /// Renders this route into a type-erased [`nativeview_view::AnyView`].
            ///
            /// - On `wasm32`, variants declared with `split = "<chunk_id>"` automatically emit
            ///   `__nv_split_<chunk_id>` and load lazily via `document.__nvHost.loadChunk`.
            /// - On native targets (`not(target_arch = "wasm32")`), every route mounts synchronously
            ///   on Frame 0 and split variants record their chunk for SSR preload discovery.
            #[allow(unused_variables, clippy::clone_on_copy)]
            pub fn render_view(&self) -> $crate::__nativeview_view::AnyView {
                match self {
                    $(
                        $(#[cfg($($cfg)*)])*
                        $name::$variant $( { $( $f ),* } )? => {
                            $crate::__nv_define_routes_view_body!(
                                [ $($split)? ],
                                [ $($view)* ],
                                [ $( $( $f : $ty ),* )? ]
                            )
                        }
                    )*
                }
            }

            /// Returns a [`crate::RouteRenderer`] backed by [`Self::render_view`].
            pub fn route_renderer() -> $crate::RouteRenderer<Self> {
                $crate::RouteRenderer::new(Self::render_view)
            }
        }
    };
}

// Split arms forward to `define_split_route!` on every target, so SSR and the browser run the same
// mount code. A separate native arm could forget to record the chunk and break hydration.
#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_view_body {
    // Unit variant, split
    ([ $chunk_id:literal ], [ || $($view:tt)+ ], []) => {{
        $crate::define_split_route!(__nv_split_route, $chunk_id, || $($view)+);
        __nv_split_route()
    }};
    // Unit variant, non-split
    ([], [ || $body:expr ], []) => {{
        $crate::__nativeview_view::AnyView::new($body)
    }};
    // Struct variant, split
    ([ $chunk_id:literal ], [ |$($arg:ident),+ $(,)?| $body:expr $(, $($hooks:tt)+)? ], [ $($f:ident : $ty:ty),+ ]) => {{
        $crate::define_split_route!(
            __nv_split_route,
            $chunk_id,
            // Typed by field, then bound by name like the non-split arm: closure arguments may
            // come in any order and skip fields.
            |$($f: $ty),+| {
                $(let _ = &$f;)+
                $(let $arg = $arg;)+
                $body
            }
            $(, $($hooks)+)?
        );
        __nv_split_route($($f.clone()),+)
    }};
    // Struct variant, non-split
    ([], [ |$($arg:ident),+ $(,)?| $body:expr ], [ $($f:ident : $ty:ty),+ ]) => {{
        $(let $arg = $arg.clone();)+
        $crate::__nativeview_view::AnyView::new($body)
    }};
}
