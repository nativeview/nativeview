#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_opt_lit {
    () => {
        ::core::option::Option::None
    };
    ($lit:literal) => {
        ::core::option::Option::Some($lit)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_parse_variant {
    ($name:ident, $variant:ident, $matched:ident, $query:ident, []) => {{
        let _ = (&$matched, &$query);
        ::core::option::Option::Some($name::$variant)
    }};
    ($name:ident, $variant:ident, $matched:ident, $query:ident, [ {} ]) => {{
        let _ = (&$matched, &$query);
        ::core::option::Option::Some($name::$variant {})
    }};
    ($name:ident, $variant:ident, $matched:ident, $query:ident, [ { $($fields:tt)+ } ]) => {{
        (|| -> ::core::option::Option<$name> {
            let _ = (&$matched, &$query);
            $crate::__nv_define_routes_parse_fields!(
                matched = $matched,
                query = $query,
                name = $name,
                variant = $variant,
                bound [],
                rest [ $($fields)+ ]
            )
        })()
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_parse_fields {
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($f:ident),* ], rest []
    ) => {
        ::core::option::Option::Some($name::$variant { $($f),* })
    };
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ #[query($qkey:literal)] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {{
        let $f: ::core::option::Option<$inner> = match $query.get_parse_result::<$inner>($qkey) {
            ::core::option::Option::None => ::core::option::Option::None,
            ::core::option::Option::Some(::core::result::Result::Ok(v)) => ::core::option::Option::Some(v),
            ::core::option::Option::Some(::core::result::Result::Err(_)) => return ::core::option::Option::None,
        };
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ #[query($qkey:literal)] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {{
        let $f: $ty = $query.get_parse::<$ty>($qkey)?;
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ #[query] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {{
        let $f: ::core::option::Option<$inner> =
            match $query.get_parse_result::<$inner>(::core::stringify!($f)) {
                ::core::option::Option::None => ::core::option::Option::None,
                ::core::option::Option::Some(::core::result::Result::Ok(v)) => ::core::option::Option::Some(v),
                ::core::option::Option::Some(::core::result::Result::Err(_)) => return ::core::option::Option::None,
            };
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ #[query] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {{
        let $f: $ty = $query.get_parse::<$ty>(::core::stringify!($f))?;
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ #[fragment] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {{
        let $f: ::core::option::Option<$inner> = match $query.fragment() {
            ::core::option::Option::None => ::core::option::Option::None,
            ::core::option::Option::Some(raw) => match raw.parse::<$inner>() {
                ::core::result::Result::Ok(v) => ::core::option::Option::Some(v),
                ::core::result::Result::Err(_) => return ::core::option::Option::None,
            },
        };
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {{
        let $f: $ty = $matched.get(::core::stringify!($f))?.parse::<$ty>().ok()?;
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_emit_to_path {
    (
        self_val = $self_val:ident,
        name = $name:ident,
        arms [
            $(
                arm {
                    cfgs [ $(#[$cfg:meta])* ]
                    variant [ $variant:ident ]
                    pat [ $pat:literal ]
                    struct_fields [ $( { $( $(#[$fattr:meta])* $f:ident : $ty:ty ),* $(,)? } )? ]
                    raw_fields [ $($raw_fields:tt)* ]
                }
            )*
        ]
    ) => {
        match *$self_val {
            $(
                $(#[$cfg])*
                $name::$variant $( { $(ref $f),* } )? => {
                    $crate::__nv_define_routes_to_path_body!(
                        $pat,
                        [ $($raw_fields)* ]
                    )
                },
            )*
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_to_path_body {
    ($pat:literal, []) => {
        $crate::route::__private::format_route_pattern(
            $pat,
            &[],
            &$crate::QueryParams::new(),
        )
    };
    ($pat:literal, [ $($fields:tt)+ ]) => {{
        #[allow(unused_mut)]
        let mut __params: ::std::vec::Vec<(&'static str, ::std::string::String)> =
            ::std::vec::Vec::new();
        #[allow(unused_mut)]
        let mut __query = $crate::QueryParams::new();
        $crate::__nv_define_routes_format_field_stmts!(
            p = __params,
            q = __query,
            rest [ $($fields)+ ]
        );
        $crate::route::__private::format_route_pattern($pat, &__params, &__query)
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_format_field_stmts {
    (p = $p:ident, q = $q:ident, rest []) => {};
    (
        p = $p:ident, q = $q:ident,
        rest [ #[query($qkey:literal)] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {
        if let ::core::option::Option::Some(v) = $f {
            $q.push($qkey, ::std::string::ToString::to_string(v));
        }
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident,
        rest [ #[query($qkey:literal)] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {
        $q.push($qkey, ::std::string::ToString::to_string($f));
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident,
        rest [ #[query] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {
        if let ::core::option::Option::Some(v) = $f {
            $q.push(::core::stringify!($f), ::std::string::ToString::to_string(v));
        }
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident,
        rest [ #[query] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {
        $q.push(::core::stringify!($f), ::std::string::ToString::to_string($f));
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident,
        rest [ #[fragment] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {
        if let ::core::option::Option::Some(v) = $f {
            $q.set_fragment(::core::option::Option::Some(::std::string::ToString::to_string(v)));
        }
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident,
        rest [ $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {
        $p.push((::core::stringify!($f), ::std::string::ToString::to_string($f)));
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, rest [ $($($rest)*)? ]);
    };
}
