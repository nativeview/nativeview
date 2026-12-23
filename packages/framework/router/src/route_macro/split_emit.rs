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
            /// - On native targets (`not(target_arch = "wasm32")`), every route mounts directly
            ///   with zero async or `LazyView` indirection.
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

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_view_body {
    // Unit variant, split, no setup, no fallback
    ([ $chunk_id:literal ], [ || $body:expr ], []) => {{
        #[cfg(target_arch = "wasm32")]
        {
            $crate::__nativeview_view::define_split_view!(__nv_split_route_chunk, $chunk_id, || $body);
            $crate::view_ui::lazy_route(__nv_split_route_chunk())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            const _: () = assert!(
                $crate::__nativeview_view::control::split::is_valid_chunk_id($chunk_id),
                "invalid split chunk_id: must be non-empty ASCII lowercase alphanumeric, `_`, or `-`"
            );
            $crate::__nativeview_view::AnyView::new($body)
        }
    }};
    // Unit variant, split, with fallback
    ([ $chunk_id:literal ], [ || $body:expr, fallback: $fallback:expr ], []) => {{
        #[cfg(target_arch = "wasm32")]
        {
            $crate::__nativeview_view::define_split_view!(__nv_split_route_chunk, $chunk_id, || $body);
            $crate::view_ui::lazy_route_with_fallback(__nv_split_route_chunk(), $fallback)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            const _: () = assert!(
                $crate::__nativeview_view::control::split::is_valid_chunk_id($chunk_id),
                "invalid split chunk_id: must be non-empty ASCII lowercase alphanumeric, `_`, or `-`"
            );
            let _ = &$fallback;
            $crate::__nativeview_view::AnyView::new($body)
        }
    }};
    // Unit variant, split, with setup
    ([ $chunk_id:literal ], [ || $body:expr, setup: |$cx:ident| $setup:expr ], []) => {{
        #[cfg(target_arch = "wasm32")]
        {
            $crate::__nativeview_view::define_split_view!(
                __nv_split_route_chunk,
                $chunk_id,
                || $body,
                setup: |$cx| $setup
            );
            $crate::view_ui::lazy_route(__nv_split_route_chunk())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            const _: () = assert!(
                $crate::__nativeview_view::control::split::is_valid_chunk_id($chunk_id),
                "invalid split chunk_id: must be non-empty ASCII lowercase alphanumeric, `_`, or `-`"
            );
            #[inline]
            fn __nv_direct_mount(
                cx: &mut $crate::__nativeview_view::context::MountCx<'_>,
                target: &mut $crate::__nativeview_view::context::ChildTarget<'_>,
            ) {
                cx.record_split_chunk($chunk_id);
                {
                    let $cx: &mut $crate::__nativeview_view::context::MountCx<'_> = cx;
                    $setup;
                }
                $crate::__nativeview_view::View::mount($body, cx, target);
            }
            $crate::__nativeview_view::AnyView::new(
                $crate::__nativeview_view::control::split::SplitMountView(__nv_direct_mount),
            )
        }
    }};
    // Unit variant, split, with setup and fallback
    ([ $chunk_id:literal ], [ || $body:expr, setup: |$cx:ident| $setup:expr, fallback: $fallback:expr ], []) => {{
        #[cfg(target_arch = "wasm32")]
        {
            $crate::__nativeview_view::define_split_view!(
                __nv_split_route_chunk,
                $chunk_id,
                || $body,
                setup: |$cx| $setup
            );
            $crate::view_ui::lazy_route_with_fallback(__nv_split_route_chunk(), $fallback)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            const _: () = assert!(
                $crate::__nativeview_view::control::split::is_valid_chunk_id($chunk_id),
                "invalid split chunk_id: must be non-empty ASCII lowercase alphanumeric, `_`, or `-`"
            );
            let _ = &$fallback;
            #[inline]
            fn __nv_direct_mount(
                cx: &mut $crate::__nativeview_view::context::MountCx<'_>,
                target: &mut $crate::__nativeview_view::context::ChildTarget<'_>,
            ) {
                cx.record_split_chunk($chunk_id);
                {
                    let $cx: &mut $crate::__nativeview_view::context::MountCx<'_> = cx;
                    $setup;
                }
                $crate::__nativeview_view::View::mount($body, cx, target);
            }
            $crate::__nativeview_view::AnyView::new(
                $crate::__nativeview_view::control::split::SplitMountView(__nv_direct_mount),
            )
        }
    }};
    // Unit variant, non-split
    ([], [ || $body:expr ], []) => {{
        $crate::__nativeview_view::AnyView::new($body)
    }};
    // Struct variant, split, no setup, no fallback
    ([ $chunk_id:literal ], [ |$($arg:ident),+ $(,)?| $body:expr ], [ $($f:ident : $ty:ty),+ ]) => {{
        #[cfg(target_arch = "wasm32")]
        {
            $crate::__nativeview_view::define_split_view!(
                __nv_split_route_chunk,
                $chunk_id,
                |$($f: $ty),+| {
                    $(let $arg = $arg;)+
                    $body
                }
            );
            $crate::view_ui::lazy_route(__nv_split_route_chunk($($f.clone()),+))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            const _: () = assert!(
                $crate::__nativeview_view::control::split::is_valid_chunk_id($chunk_id),
                "invalid split chunk_id: must be non-empty ASCII lowercase alphanumeric, `_`, or `-`"
            );
            $(let $arg = $arg.clone();)+
            $crate::__nativeview_view::AnyView::new($body)
        }
    }};
    // Struct variant, split, with fallback
    ([ $chunk_id:literal ], [ |$($arg:ident),+ $(,)?| $body:expr, fallback: $fallback:expr ], [ $($f:ident : $ty:ty),+ ]) => {{
        #[cfg(target_arch = "wasm32")]
        {
            $crate::__nativeview_view::define_split_view!(
                __nv_split_route_chunk,
                $chunk_id,
                |$($f: $ty),+| {
                    $(let $arg = $arg;)+
                    $body
                }
            );
            $crate::view_ui::lazy_route_with_fallback(__nv_split_route_chunk($($f.clone()),+), $fallback)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            const _: () = assert!(
                $crate::__nativeview_view::control::split::is_valid_chunk_id($chunk_id),
                "invalid split chunk_id: must be non-empty ASCII lowercase alphanumeric, `_`, or `-`"
            );
            let _ = &$fallback;
            $(let $arg = $arg.clone();)+
            $crate::__nativeview_view::AnyView::new($body)
        }
    }};
    // Struct variant, non-split
    ([], [ |$($arg:ident),+ $(,)?| $body:expr ], [ $($f:ident : $ty:ty),+ ]) => {{
        $(let $arg = $arg.clone();)+
        $crate::__nativeview_view::AnyView::new($body)
    }};
}
