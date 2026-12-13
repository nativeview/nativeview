//! Zero-proc-macro declarative [`define_routes!`] macro implementation.

/// Zero-proc-macro declarative route definition macro generating a typed `enum` and its
/// [`crate::Routable`] implementation.
///
/// Supports:
/// - Static segments: `#[route("/settings/profile", title = "Profile")]`
/// - Typed path parameters via `FromStr`: `#[route("/issues/:id")] Issue { id: u64 }`
/// - Catch-all wildcards: `#[route("/docs/*slug")] Docs { slug: String }`
/// - Required and optional query parameters (`#[query]` / `#[query("custom_key")]`)
/// - Optional `#fragment` capture (`#[fragment] hash: Option<String>`)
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
                    ident [ $variant:ident ]
                    fields [ $($fields:tt)* ]
                }
            )*
        ]
        cur_cfgs []
        cur_meta []
        cur_route []
        rest []
    ) => {
        $crate::__nv_define_routes_emit_enum! {
            meta [ $(#[$enum_meta])* ]
            vis [ $vis ]
            name [ $name ]
            variants []
            rest [
                $(
                    variant {
                        meta [ $(#[cfg($($cfg)*)])* $(#[$var_meta])* ]
                        ident [ $variant ]
                        fields [ $($fields)* ]
                    }
                )*
            ]
        }

        impl $crate::Routable for $name {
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
                                [ $($fields)* ]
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
                    arms [],
                    rest [
                        $(
                            arm {
                                cfgs [ $(#[cfg($($cfg)*)])* ]
                                variant [ $variant ]
                                pat [ $pat ]
                                fields [ $($fields)* ]
                            }
                        )*
                    ]
                }
            }

            fn title(&self) -> ::core::option::Option<&'static str> {
                $crate::__nv_define_routes_emit_title! {
                    self_val = self,
                    name = $name,
                    arms [],
                    rest [
                        $(
                            arm {
                                cfgs [ $(#[cfg($($cfg)*)])* ]
                                variant [ $variant ]
                                title [ $($title)? ]
                                fields [ $($fields)* ]
                            }
                        )*
                    ]
                }
            }

            fn route_pattern(&self) -> ::core::option::Option<&'static str> {
                $crate::__nv_define_routes_emit_pattern! {
                    self_val = self,
                    name = $name,
                    arms [],
                    rest [
                        $(
                            arm {
                                cfgs [ $(#[cfg($($cfg)*)])* ]
                                variant [ $variant ]
                                pat [ $pat ]
                                fields [ $($fields)* ]
                            }
                        )*
                    ]
                }
            }
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed $parsed:tt
        cur_cfgs [ $($cur_cfgs:tt)* ] cur_meta $cur_meta:tt cur_route $cur_route:tt
        rest [ #[cfg($($cfg:tt)*)] $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name parsed $parsed
            cur_cfgs [ $($cur_cfgs)* #[cfg($($cfg)*)] ] cur_meta $cur_meta cur_route $cur_route
            rest [ $($tail)* ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed $parsed:tt
        cur_cfgs $cur_cfgs:tt cur_meta $cur_meta:tt cur_route []
        rest [ #[route($pat:literal $(, title = $title:literal)?)] $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name parsed $parsed
            cur_cfgs $cur_cfgs cur_meta $cur_meta
            cur_route [ pat [ $pat ] title [ $($title)? ] ]
            rest [ $($tail)* ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed $parsed:tt
        cur_cfgs $cur_cfgs:tt cur_meta [ $($cur_meta:tt)* ] cur_route $cur_route:tt
        rest [ #[$other_meta:meta] $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name parsed $parsed
            cur_cfgs $cur_cfgs cur_meta [ $($cur_meta)* #[$other_meta] ] cur_route $cur_route
            rest [ $($tail)* ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs $cur_cfgs:tt cur_meta $cur_meta:tt
        cur_route [ pat [ $pat:literal ] title [ $($title:literal)? ] ]
        rest [ $variant:ident { $($fields:tt)* } $(, $($tail:tt)*)? ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs $cur_cfgs meta $cur_meta pat [ $pat ] title [ $($title)? ]
                    ident [ $variant ] fields [ $($fields)* ]
                }
            ]
            cur_cfgs [] cur_meta [] cur_route []
            rest [ $($($tail)*)? ]
        }
    };
    (
        enum_meta $enum_meta:tt vis $vis:tt name $name:tt parsed [ $($parsed:tt)* ]
        cur_cfgs $cur_cfgs:tt cur_meta $cur_meta:tt
        cur_route [ pat [ $pat:literal ] title [ $($title:literal)? ] ]
        rest [ $variant:ident $(, $($tail:tt)*)? ]
    ) => {
        $crate::__nv_define_routes_parse_variants! {
            enum_meta $enum_meta vis $vis name $name
            parsed [
                $($parsed)*
                variant {
                    cfgs $cur_cfgs meta $cur_meta pat [ $pat ] title [ $($title)? ]
                    ident [ $variant ] fields []
                }
            ]
            cur_cfgs [] cur_meta [] cur_route []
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
        variants [ $($done:tt)* ]
        rest []
    ) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        $(#[$enum_meta])*
        $vis enum $name {
            $($done)*
        }
    };
    (
        meta [ $($enum_meta:tt)* ]
        vis [ $vis:vis ]
        name [ $name:ident ]
        variants [ $($done:tt)* ]
        rest [
            variant { meta [ $(#[$var_meta:meta])* ] ident [ $variant:ident ] fields [] }
            $($tail:tt)*
        ]
    ) => {
        $crate::__nv_define_routes_emit_enum! {
            meta [ $($enum_meta)* ]
            vis [ $vis ]
            name [ $name ]
            variants [ $($done)* $(#[$var_meta])* $variant, ]
            rest [ $($tail)* ]
        }
    };
    (
        meta [ $($enum_meta:tt)* ]
        vis [ $vis:vis ]
        name [ $name:ident ]
        variants [ $($done:tt)* ]
        rest [
            variant { meta [ $(#[$var_meta:meta])* ] ident [ $variant:ident ] fields [ $($raw_fields:tt)+ ] }
            $($tail:tt)*
        ]
    ) => {
        $crate::__nv_define_routes_strip_fields! {
            acc []
            rest [ $($raw_fields)+ ]
            cont {
                meta [ $($enum_meta)* ]
                vis [ $vis ]
                name [ $name ]
                variants [ $($done)* ]
                cur_meta [ $(#[$var_meta])* ]
                cur_ident [ $variant ]
                tail [ $($tail)* ]
            }
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_strip_fields {
    (
        acc [ $($acc:tt)* ]
        rest []
        cont {
            meta [ $($enum_meta:tt)* ]
            vis [ $vis:vis ]
            name [ $name:ident ]
            variants [ $($done:tt)* ]
            cur_meta [ $(#[$var_meta:meta])* ]
            cur_ident [ $variant:ident ]
            tail [ $($tail:tt)* ]
        }
    ) => {
        $crate::__nv_define_routes_emit_enum! {
            meta [ $($enum_meta)* ]
            vis [ $vis ]
            name [ $name ]
            variants [ $($done)* $(#[$var_meta])* $variant { $($acc)* }, ]
            rest [ $($tail)* ]
        }
    };
    (acc [ $($acc:tt)* ] rest [ #[query($qkey:literal)] $f:ident : $ty:ty $(, $($rest:tt)*)? ] cont $cont:tt) => {
        $crate::__nv_define_routes_strip_fields! { acc [ $($acc)* $f : $ty, ] rest [ $($($rest)*)? ] cont $cont }
    };
    (acc [ $($acc:tt)* ] rest [ #[query] $f:ident : $ty:ty $(, $($rest:tt)*)? ] cont $cont:tt) => {
        $crate::__nv_define_routes_strip_fields! { acc [ $($acc)* $f : $ty, ] rest [ $($($rest)*)? ] cont $cont }
    };
    (acc [ $($acc:tt)* ] rest [ #[fragment] $f:ident : $ty:ty $(, $($rest:tt)*)? ] cont $cont:tt) => {
        $crate::__nv_define_routes_strip_fields! { acc [ $($acc)* $f : $ty, ] rest [ $($($rest)*)? ] cont $cont }
    };
    (acc [ $($acc:tt)* ] rest [ $f:ident : $ty:ty $(, $($rest:tt)*)? ] cont $cont:tt) => {
        $crate::__nv_define_routes_strip_fields! { acc [ $($acc)* $f : $ty, ] rest [ $($($rest)*)? ] cont $cont }
    };
}

mod emit;
