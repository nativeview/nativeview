//! Zero-proc-macro declarative [`define_routes!`] macro implementation.

/// Zero-proc-macro declarative route definition macro generating a typed `enum` and its
/// [`crate::Routable`] implementation.
///
/// Supports:
/// - Static segments: `#[route("/settings/profile", title = "Profile")]`
/// - Typed path parameters via `FromStr`: `#[route("/issues/:id")] Issue { id: u64 }`. For text, use
///   [`crate::Segment`]: a `String` could be empty, and no address has an empty segment
/// - Catch-all wildcards: `#[route("/docs/*slug")] Docs { slug: String }`; as `Option<String>` the
///   rest may be empty, so `#[route("/*path")] NotFound { path: Option<String> }` takes every
///   address no variant above it matched
/// - Nested routes: `#[route("/projects/:id/*page")] Project { id: u64, #[nest] page: PageRoute }`,
///   where `PageRoute` is another route enum with its own query and fragment
/// - Query parameters (`#[query]` / `#[query("custom_key")]`): required (`T`), optional
///   (`Option<T>`), repeated (`Vec<T>`), and with a default (`#[query(default)]` /
///   `#[query("custom_key", default)]`), which is left out of the address; a value of the last three
///   that does not parse counts as missing, it never loses the page
/// - Optional `#fragment` capture (`#[fragment] hash: Option<String>`)
///
/// The path identifies the view: it is rebuilt when a path field changes. Query and fragment are
/// the state of the view: they change in place ([`crate::use_url_state`]).
///
/// # Example
/// ```rust
/// use nativeview_router::{define_routes, QueryParams, Routable};
///
/// define_routes! {
///     pub enum AppRoute {
///         #[route("/", title = "Home")]
///         Home,
///         #[route("/issues/:id", title = "Issue")]
///         Issue {
///             id: u64,
///             #[query]
///             tab: Option<String>,
///         },
///         #[route("/docs/*slug", title = "Docs")]
///         Docs { slug: String },
///     }
/// }
///
/// let parsed = AppRoute::parse_uri("/issues/42?tab=comments").unwrap();
/// assert_eq!(parsed, AppRoute::Issue { id: 42, tab: Some("comments".into()) });
/// assert_eq!(parsed.to_path(), "/issues/42?tab=comments");
/// ```
///
/// What an address could not hold does not compile: a path field that may be empty,
///
/// ```compile_fail,E0080
/// nativeview_router::define_routes! {
///     enum Route {
///         #[route("/people/:name")]
///         Person { name: String },
///     }
/// }
/// ```
///
/// and one name for two values, here of the frame and of the page inside of it.
///
/// ```compile_fail,E0080
/// nativeview_router::define_routes! {
///     enum Page {
///         #[route("/")]
///         Files { #[query] tab: Option<String> },
///     }
/// }
/// nativeview_router::define_routes! {
///     enum Route {
///         #[route("/projects/:id/*page")]
///         Project { id: u32, #[query] tab: Option<String>, #[nest] page: Page },
///     }
/// }
/// ```
#[macro_export]
macro_rules! define_routes {
    (
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident {
            $($body:tt)*
        }
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta [ $(#[$enum_meta])* ]
            vis [ $vis ]
            name [ $name ]
            parsed []
            cur_cfgs []
            cur_meta []
            cur_route []
            cur_view []
            rest [ $($body)* ]
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_parse_variants {
    (
        enum_meta [ $(#[$enum_meta:meta])* ]
        vis [ $vis:vis ]
        name [ $name:ident ]
        parsed [
            $(
                variant {
                    cfgs [ $(#[cfg($($cfg:tt)*)])* ]
                    meta [ $(#[$var_meta:meta])* ]
                    pat [ $pat:literal ]
                    title [ $($title:literal)? ]
                    split [ $($split:literal)? ]
                    view [ $($view:tt)* ]
                    ident [ $variant:ident ]
                    pat_tail [ $($pat_tail:tt)* ]
                    struct_fields [ $($struct_fields:tt)* ]
                    raw_fields [ $($raw_fields:tt)* ]
                }
            )*
        ]
        cur_cfgs []
        cur_meta []
        cur_route []
        cur_view []
        rest []
    ) => {
        $crate::__nv_define_routes_emit_enum! {
            meta [ $(#[$enum_meta])* ]
            vis [ $vis ]
            name [ $name ]
            variants [
                $(
                    variant {
                        meta [ $(#[cfg($($cfg)*)])* $(#[$var_meta])* ]
                        ident [ $variant ]
                        struct_fields [ $($struct_fields)* ]
                    }
                )*
            ]
        }

        const _: () = {
            $(
                $(#[cfg($($cfg)*)])*
                $crate::__nv_define_routes_check_path!($pat, [ $($raw_fields)* ]);
            )*
            assert!(
                !<$name as $crate::Routable>::QUERY.clash(),
                "a query parameter is there twice: in one variant, or in a frame and in its `#[nest]`ed page. \
                 Give one of them another name with `#[query(\"name\")]`",
            );
        };

        #[allow(deprecated)]
        impl $crate::Routable for $name {
            const QUERY: $crate::route::__private::QueryNames = $crate::route::__private::QueryNames(&[
                $(
                    $(#[cfg($($cfg)*)])*
                    $crate::__nv_define_routes_query_names!([] [ $($raw_fields)* ]),
                )*
            ]);

            fn parse_path(path: &str, query: &$crate::QueryParams) -> ::core::option::Option<Self> {
                let _ = (path, query);
                $(
                    $(#[cfg($($cfg)*)])*
                    if let ::core::option::Option::Some(matched) =
                        $crate::route::__private::match_route_pattern($pat, path)
                    {
                        if let ::core::option::Option::Some(route) =
                            $crate::__nv_define_routes_parse_variant!(
                                $name,
                                $variant,
                                matched,
                                query,
                                [ $($struct_fields)* ]
                            )
                        {
                            return ::core::option::Option::Some(route);
                        }
                    }
                )*
                ::core::option::Option::None
            }

            fn to_path(&self) -> ::std::string::String {
                $crate::__nv_define_routes_emit_to_path! {
                    self_val = self,
                    name = $name,
                    arms [
                        $(
                            arm {
                                cfgs [ $(#[cfg($($cfg)*)])* ]
                                variant [ $variant ]
                                pat [ $pat ]
                                struct_fields [ $($struct_fields)* ]
                                raw_fields [ $($raw_fields)* ]
                            }
                        )*
                    ]
                }
            }

            fn is_query_default(&self, name: &str, value: &str) -> bool {
                let _ = (name, value);
                match *self {
                    $(
                        $(#[cfg($($cfg)*)])*
                        $name::$variant $($pat_tail)* => {
                            $crate::__nv_query_default!(self, $name, $variant, name, value, [ $($raw_fields)* ]);
                            false
                        }
                    )*
                }
            }

            fn view_paths(&self) -> ::std::vec::Vec<::std::string::String> {
                $(
                    $(#[cfg($($cfg)*)])*
                    $crate::__nv_define_routes_nested_paths!($name, $variant, self, [ $($raw_fields)* ]);
                )*
                $crate::route::__private::own_view_path(self)
            }

            fn title(&self) -> ::core::option::Option<&'static str> {
                match *self {
                    $(
                        $(#[cfg($($cfg)*)])*
                        $name::$variant $($pat_tail)* => $crate::__nv_define_routes_opt_lit!($($title)?),
                    )*
                }
            }

            fn route_pattern(&self) -> ::core::option::Option<&'static str> {
                match *self {
                    $(
                        $(#[cfg($($cfg)*)])*
                        $name::$variant $($pat_tail)* => ::core::option::Option::Some($pat),
                    )*
                }
            }

            fn split_chunk_id(&self) -> ::core::option::Option<&'static str> {
                match *self {
                    $(
                        $(#[cfg($($cfg)*)])*
                        $name::$variant $($pat_tail)* => $crate::__nv_define_routes_opt_lit!($($split)?),
                    )*
                }
            }
        }

        $crate::__nv_define_routes_emit_views! {
            name [ $name ]
            has_any_view [ $( $($view)* )* ]
            arms [
                $(
                    arm {
                        cfgs [ $(#[cfg($($cfg)*)])* ]
                        variant [ $variant ]
                        split [ $($split)? ]
                        view [ $($view)* ]
                        struct_fields [ $($struct_fields)* ]
                    }
                )*
            ]
        }
    };
    // Fast paths combining common doc / cfg / route / variant sequences into 1 recursion step
    // so 50+ variant enums stay well under Rust's default `recursion_limit = 128`.
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs [ $($cur_cfgs:tt)* ] cur_meta [ $($cur_meta:tt)* ] cur_route [] cur_view []
        rest [
            #[doc = $doc:expr]
            #[cfg($($cfg:tt)*)]
            #[route($pat:literal $(, title = $title:literal)? $(, split = $split:literal)?)]
            $variant:ident { $($fields:tt)* }
            $(, $($tail:tt)*)?
        ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs [ $($cur_cfgs)* #[cfg($($cfg)*)] ]
                    meta [ $($cur_meta)* #[doc = $doc] ]
                    pat [ $pat ] title [ $($title)? ] split [ $($split)? ] view []
                    ident [ $variant ]
                    pat_tail [ { .. } ]
                    struct_fields [ { $($fields)* } ]
                    raw_fields [ $($fields)* ]
                }
            ]
            cur_cfgs [] cur_meta [] cur_route [] cur_view []
            rest [ $($($tail)*)? ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs [ $($cur_cfgs:tt)* ] cur_meta [ $($cur_meta:tt)* ] cur_route [] cur_view []
        rest [
            #[doc = $doc:expr]
            #[cfg($($cfg:tt)*)]
            #[route($pat:literal $(, title = $title:literal)? $(, split = $split:literal)?)]
            $variant:ident
            $(, $($tail:tt)*)?
        ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs [ $($cur_cfgs)* #[cfg($($cfg)*)] ]
                    meta [ $($cur_meta)* #[doc = $doc] ]
                    pat [ $pat ] title [ $($title)? ] split [ $($split)? ] view []
                    ident [ $variant ]
                    pat_tail []
                    struct_fields []
                    raw_fields []
                }
            ]
            cur_cfgs [] cur_meta [] cur_route [] cur_view []
            rest [ $($($tail)*)? ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs [ $($cur_cfgs:tt)* ] cur_meta [ $($cur_meta:tt)* ] cur_route [] cur_view []
        rest [
            #[doc = $doc:expr]
            #[route($pat:literal $(, title = $title:literal)? $(, split = $split:literal)?)]
            $variant:ident { $($fields:tt)* }
            $(, $($tail:tt)*)?
        ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs [ $($cur_cfgs)* ]
                    meta [ $($cur_meta)* #[doc = $doc] ]
                    pat [ $pat ] title [ $($title)? ] split [ $($split)? ] view []
                    ident [ $variant ]
                    pat_tail [ { .. } ]
                    struct_fields [ { $($fields)* } ]
                    raw_fields [ $($fields)* ]
                }
            ]
            cur_cfgs [] cur_meta [] cur_route [] cur_view []
            rest [ $($($tail)*)? ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs [ $($cur_cfgs:tt)* ] cur_meta [ $($cur_meta:tt)* ] cur_route [] cur_view []
        rest [
            #[doc = $doc:expr]
            #[route($pat:literal $(, title = $title:literal)? $(, split = $split:literal)?)]
            $variant:ident
            $(, $($tail:tt)*)?
        ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs [ $($cur_cfgs)* ]
                    meta [ $($cur_meta)* #[doc = $doc] ]
                    pat [ $pat ] title [ $($title)? ] split [ $($split)? ] view []
                    ident [ $variant ]
                    pat_tail []
                    struct_fields []
                    raw_fields []
                }
            ]
            cur_cfgs [] cur_meta [] cur_route [] cur_view []
            rest [ $($($tail)*)? ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs [ $($cur_cfgs:tt)* ] cur_meta $cur_meta:tt cur_route [] cur_view []
        rest [
            #[cfg($($cfg:tt)*)]
            #[route($pat:literal $(, title = $title:literal)? $(, split = $split:literal)?)]
            $variant:ident { $($fields:tt)* }
            $(, $($tail:tt)*)?
        ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs [ $($cur_cfgs)* #[cfg($($cfg)*)] ]
                    meta $cur_meta
                    pat [ $pat ] title [ $($title)? ] split [ $($split)? ] view []
                    ident [ $variant ]
                    pat_tail [ { .. } ]
                    struct_fields [ { $($fields)* } ]
                    raw_fields [ $($fields)* ]
                }
            ]
            cur_cfgs [] cur_meta [] cur_route [] cur_view []
            rest [ $($($tail)*)? ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs [ $($cur_cfgs:tt)* ] cur_meta $cur_meta:tt cur_route [] cur_view []
        rest [
            #[cfg($($cfg:tt)*)]
            #[route($pat:literal $(, title = $title:literal)? $(, split = $split:literal)?)]
            $variant:ident
            $(, $($tail:tt)*)?
        ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs [ $($cur_cfgs)* #[cfg($($cfg)*)] ]
                    meta $cur_meta
                    pat [ $pat ] title [ $($title)? ] split [ $($split)? ] view []
                    ident [ $variant ]
                    pat_tail []
                    struct_fields []
                    raw_fields []
                }
            ]
            cur_cfgs [] cur_meta [] cur_route [] cur_view []
            rest [ $($($tail)*)? ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs $cur_cfgs:tt cur_meta $cur_meta:tt cur_route [] cur_view []
        rest [
            #[route($pat:literal $(, title = $title:literal)? $(, split = $split:literal)?)]
            $variant:ident { $($fields:tt)* }
            $(, $($tail:tt)*)?
        ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs $cur_cfgs meta $cur_meta
                    pat [ $pat ] title [ $($title)? ] split [ $($split)? ] view []
                    ident [ $variant ]
                    pat_tail [ { .. } ]
                    struct_fields [ { $($fields)* } ]
                    raw_fields [ $($fields)* ]
                }
            ]
            cur_cfgs [] cur_meta [] cur_route [] cur_view []
            rest [ $($($tail)*)? ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs $cur_cfgs:tt cur_meta $cur_meta:tt cur_route [] cur_view []
        rest [
            #[route($pat:literal $(, title = $title:literal)? $(, split = $split:literal)?)]
            $variant:ident
            $(, $($tail:tt)*)?
        ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs $cur_cfgs meta $cur_meta
                    pat [ $pat ] title [ $($title)? ] split [ $($split)? ] view []
                    ident [ $variant ]
                    pat_tail []
                    struct_fields []
                    raw_fields []
                }
            ]
            cur_cfgs [] cur_meta [] cur_route [] cur_view []
            rest [ $($($tail)*)? ]
        }
    };
    // Batch consecutive doc comments to keep recursion shallow on multi-line docs.
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed $parsed:tt
        cur_cfgs $cur_cfgs:tt cur_meta [ $($cur_meta:tt)* ] cur_route $cur_route:tt cur_view $cur_view:tt
        rest [ #[doc = $d1:expr] #[doc = $d2:expr] #[doc = $d3:expr] #[doc = $d4:expr] $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name parsed $parsed
            cur_cfgs $cur_cfgs
            cur_meta [ $($cur_meta)* #[doc = $d1] #[doc = $d2] #[doc = $d3] #[doc = $d4] ]
            cur_route $cur_route cur_view $cur_view
            rest [ $($tail)* ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed $parsed:tt
        cur_cfgs $cur_cfgs:tt cur_meta [ $($cur_meta:tt)* ] cur_route $cur_route:tt cur_view $cur_view:tt
        rest [ #[doc = $d1:expr] #[doc = $d2:expr] $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name parsed $parsed
            cur_cfgs $cur_cfgs
            cur_meta [ $($cur_meta)* #[doc = $d1] #[doc = $d2] ]
            cur_route $cur_route cur_view $cur_view
            rest [ $($tail)* ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed $parsed:tt
        cur_cfgs [ $($cur_cfgs:tt)* ] cur_meta $cur_meta:tt cur_route $cur_route:tt cur_view $cur_view:tt
        rest [ #[cfg($($cfg:tt)*)] $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name parsed $parsed
            cur_cfgs [ $($cur_cfgs)* #[cfg($($cfg)*)] ] cur_meta $cur_meta cur_route $cur_route cur_view $cur_view
            rest [ $($tail)* ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed $parsed:tt
        cur_cfgs $cur_cfgs:tt cur_meta $cur_meta:tt cur_route [] cur_view $cur_view:tt
        rest [ #[route($pat:literal $(, title = $title:literal)? $(, split = $split:literal)?)] $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name parsed $parsed
            cur_cfgs $cur_cfgs cur_meta $cur_meta
            cur_route [ pat [ $pat ] title [ $($title)? ] split [ $($split)? ] ]
            cur_view $cur_view
            rest [ $($tail)* ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed $parsed:tt
        cur_cfgs $cur_cfgs:tt cur_meta $cur_meta:tt cur_route $cur_route:tt cur_view []
        rest [ #[view($($view:tt)*)] $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name parsed $parsed
            cur_cfgs $cur_cfgs cur_meta $cur_meta
            cur_route $cur_route
            cur_view [ $($view)* ]
            rest [ $($tail)* ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed $parsed:tt
        cur_cfgs $cur_cfgs:tt cur_meta [ $($cur_meta:tt)* ] cur_route $cur_route:tt cur_view $cur_view:tt
        rest [ #[$other_meta:meta] $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name parsed $parsed
            cur_cfgs $cur_cfgs cur_meta [ $($cur_meta)* #[$other_meta] ] cur_route $cur_route cur_view $cur_view
            rest [ $($tail)* ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs $cur_cfgs:tt cur_meta $cur_meta:tt
        cur_route [ pat [ $pat:literal ] title [ $($title:literal)? ] split [ $($split:literal)? ] ]
        cur_view $cur_view:tt
        rest [ $variant:ident { $($fields:tt)* } $(, $($tail:tt)*)? ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs $cur_cfgs meta $cur_meta pat [ $pat ] title [ $($title)? ] split [ $($split)? ] view $cur_view
                    ident [ $variant ]
                    pat_tail [ { .. } ]
                    struct_fields [ { $($fields)* } ]
                    raw_fields [ $($fields)* ]
                }
            ]
            cur_cfgs [] cur_meta [] cur_route [] cur_view []
            rest [ $($($tail)*)? ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs $cur_cfgs:tt cur_meta $cur_meta:tt
        cur_route [ pat [ $pat:literal ] title [ $($title:literal)? ] split [ $($split:literal)? ] ]
        cur_view $cur_view:tt
        rest [ $variant:ident $(, $($tail:tt)*)? ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs $cur_cfgs meta $cur_meta pat [ $pat ] title [ $($title)? ] split [ $($split)? ] view $cur_view
                    ident [ $variant ]
                    pat_tail []
                    struct_fields []
                    raw_fields []
                }
            ]
            cur_cfgs [] cur_meta [] cur_route [] cur_view []
            rest [ $($($tail)*)? ]
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_emit_enum {
    (
        meta [ $(#[$enum_meta:meta])* ]
        vis [ $vis:vis ]
        name [ $name:ident ]
        variants [
            $(
                variant {
                    meta [ $(#[$var_meta:meta])* ]
                    ident [ $variant:ident ]
                    struct_fields [ $( { $( $(#[$fattr:meta])* $f:ident : $ty:ty ),* $(,)? } )? ]
                }
            )*
        ]
    ) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        $(#[$enum_meta])*
        $vis enum $name {
            $(
                $(#[$var_meta])*
                $variant $( { $($f : $ty,)* } )?,
            )*
        }
    };
}

mod emit;
mod split_emit;
