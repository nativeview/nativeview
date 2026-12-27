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
        bound $bound:tt, rest [ #[doc = $doc:expr] $($rest:tt)* ]
    ) => {
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound $bound, rest [ $($rest)* ]
        )
    };
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($f:ident),* ], rest []
    ) => {
        ::core::option::Option::Some($name::$variant { $($f),* })
    };
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ #[query(default)] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {{
        let $f: $ty = $query.get_parse::<$ty>(::core::stringify!($f)).unwrap_or_default();
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ #[query($qkey:literal, default)] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {{
        let $f: $ty = $query.get_parse::<$ty>($qkey).unwrap_or_default();
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ #[query($qkey:literal)] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {{
        let $f: ::core::option::Option<$inner> = $query.get_parse::<$inner>($qkey);
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ #[query($qkey:literal)] $f:ident : Vec<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {{
        let $f: ::std::vec::Vec<$inner> = $query
            .get_all($qkey)
            .filter_map(|raw| raw.parse::<$inner>().ok())
            .collect();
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
        let $f: ::core::option::Option<$inner> = $query.get_parse::<$inner>(::core::stringify!($f));
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ #[query] $f:ident : Vec<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {{
        let $f: ::std::vec::Vec<$inner> = $query
            .get_all(::core::stringify!($f))
            .filter_map(|raw| raw.parse::<$inner>().ok())
            .collect();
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
        let $f: ::core::option::Option<$inner> = $query.fragment().and_then(|raw| raw.parse::<$inner>().ok());
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ #[nest] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {{
        let $f: $ty = <$ty as $crate::Routable>::parse_path($matched.rest(), $query)?;
        $crate::__nv_define_routes_parse_fields!(
            matched = $matched, query = $query, name = $name, variant = $variant,
            bound [ $($b,)* $f ], rest [ $($($rest)*)? ]
        )
    }};
    (
        matched = $matched:ident, query = $query:ident, name = $name:ident, variant = $variant:ident,
        bound [ $($b:ident),* ],
        rest [ $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {{
        let $f: ::core::option::Option<$inner> = match $matched.get(::core::stringify!($f)) {
            ::core::option::Option::None => ::core::option::Option::None,
            ::core::option::Option::Some(raw) => ::core::option::Option::Some(raw.parse::<$inner>().ok()?),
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
            "",
            &$crate::QueryParams::new(),
        )
    };
    ($pat:literal, [ $($fields:tt)+ ]) => {{
        #[allow(unused_mut)]
        let mut __params: ::std::vec::Vec<(&'static str, ::std::string::String)> =
            ::std::vec::Vec::new();
        #[allow(unused_mut)]
        let mut __query = $crate::QueryParams::new();
        #[allow(unused_mut)]
        let mut __rest = ::std::string::String::new();
        $crate::__nv_define_routes_format_field_stmts!(
            p = __params,
            q = __query,
            n = __rest,
            rest [ $($fields)+ ]
        );
        $crate::route::__private::format_route_pattern($pat, &__params, &__rest, &__query)
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_format_field_stmts {
    (p = $p:ident, q = $q:ident, n = $n:ident, rest [ #[doc = $doc:expr] $($rest:tt)* ]) => {
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($rest)* ]);
    };
    (p = $p:ident, q = $q:ident, n = $n:ident, rest []) => {};
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ #[query(default)] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {
        if *$f != <$ty as ::core::default::Default>::default() {
            $q.push(::core::stringify!($f), ::std::string::ToString::to_string($f));
        }
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ #[query($qkey:literal, default)] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {
        if *$f != <$ty as ::core::default::Default>::default() {
            $q.push($qkey, ::std::string::ToString::to_string($f));
        }
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ #[query($qkey:literal)] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {
        if let ::core::option::Option::Some(v) = $f {
            $q.push($qkey, ::std::string::ToString::to_string(v));
        }
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ #[query($qkey:literal)] $f:ident : Vec<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {
        for v in $f {
            $q.push($qkey, ::std::string::ToString::to_string(v));
        }
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ #[query($qkey:literal)] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {
        $q.push($qkey, ::std::string::ToString::to_string($f));
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ #[query] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {
        if let ::core::option::Option::Some(v) = $f {
            $q.push(::core::stringify!($f), ::std::string::ToString::to_string(v));
        }
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ #[query] $f:ident : Vec<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {
        for v in $f {
            $q.push(::core::stringify!($f), ::std::string::ToString::to_string(v));
        }
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ #[query] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {
        $q.push(::core::stringify!($f), ::std::string::ToString::to_string($f));
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ #[fragment] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {
        if let ::core::option::Option::Some(v) = $f {
            $q.set_fragment(::core::option::Option::Some(::std::string::ToString::to_string(v)));
        }
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ #[nest] $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {
        $n = $q.merge_uri(&$crate::Routable::to_path($f));
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]
    ) => {
        if let ::core::option::Option::Some(v) = $f {
            $p.push((::core::stringify!($f), ::std::string::ToString::to_string(v)));
        }
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
    (
        p = $p:ident, q = $q:ident, n = $n:ident,
        rest [ $f:ident : $ty:ty $(, $($rest:tt)*)? ]
    ) => {
        $p.push((::core::stringify!($f), ::std::string::ToString::to_string($f)));
        $crate::__nv_define_routes_format_field_stmts!(p = $p, q = $q, n = $n, rest [ $($($rest)*)? ]);
    };
}

/// Returns from `view_paths` when `$self_val` is `$variant` and has a `#[nest]` field.
#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_nested_paths {
    ($name:ident, $variant:ident, $self_val:ident, []) => {};
    ($name:ident, $variant:ident, $self_val:ident, [ #[doc = $doc:expr] $($rest:tt)* ]) => {
        $crate::__nv_define_routes_nested_paths!($name, $variant, $self_val, [ $($rest)* ]);
    };
    ($name:ident, $variant:ident, $self_val:ident, [ #[nest] $f:ident : $ty:ty $(, $($rest:tt)*)? ]) => {
        if let $name::$variant { $f: nested, .. } = $self_val {
            return $crate::route::__private::nested_view_paths($self_val, nested);
        }
    };
    ($name:ident, $variant:ident, $self_val:ident, [ $(#[$attr:meta])? $f:ident : $ty:ty $(, $($rest:tt)*)? ]) => {
        $crate::__nv_define_routes_nested_paths!($name, $variant, $self_val, [ $($($rest)*)? ]);
    };
}

/// Refuses types of `:param` fields that can be empty.
#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_check_path {
    ($pat:literal, []) => {};
    ($pat:literal, [ #[doc = $doc:expr] $($rest:tt)* ]) => {
        $crate::__nv_define_routes_check_path!($pat, [ $($rest)* ]);
    };
    ($pat:literal, [ #[$attr:meta] $f:ident : $ty:ty $(, $($rest:tt)*)? ]) => {
        $crate::__nv_define_routes_check_path!($pat, [ $($($rest)*)? ]);
    };
    ($pat:literal, [ $f:ident : String $(, $($rest:tt)*)? ]) => {
        assert!(
            !$crate::route::__private::is_param($pat, ::core::stringify!($f)),
            ::core::concat!("`", ::core::stringify!($f), "` in `", $pat, "`: no address has an empty path segment. Use `nativeview_router::Segment`"),
        );
        $crate::__nv_define_routes_check_path!($pat, [ $($($rest)*)? ]);
    };
    ($pat:literal, [ $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ]) => {
        assert!(
            !$crate::route::__private::is_param($pat, ::core::stringify!($f)),
            ::core::concat!("`", ::core::stringify!($f), "` in `", $pat, "`: only a wildcard can be missing. Add a route without it"),
        );
        $crate::__nv_define_routes_check_path!($pat, [ $($($rest)*)? ]);
    };
    ($pat:literal, [ $f:ident : $ty:ty $(, $($rest:tt)*)? ]) => {
        $crate::__nv_define_routes_check_path!($pat, [ $($($rest)*)? ]);
    };
}

/// `VariantNames` of the fields of one variant.
#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_query_names {
    ([ $($own:expr,)* ] []) => {
        $crate::route::__private::VariantNames { own: &[ $($own),* ], nested: ::core::option::Option::None }
    };
    ($own:tt [ #[doc = $doc:expr] $($rest:tt)* ]) => {
        $crate::__nv_define_routes_query_names!($own [ $($rest)* ])
    };
    ([ $($own:expr,)* ] [ #[query($key:literal $(, default)?)] $f:ident : $ty:ty $(, $($rest:tt)*)? ]) => {
        $crate::__nv_define_routes_query_names!([ $($own,)* $key, ] [ $($($rest)*)? ])
    };
    ([ $($own:expr,)* ] [ #[query $((default))?] $f:ident : $ty:ty $(, $($rest:tt)*)? ]) => {
        $crate::__nv_define_routes_query_names!([ $($own,)* ::core::stringify!($f), ] [ $($($rest)*)? ])
    };
    ([ $($own:expr,)* ] [ #[fragment] $f:ident : $ty:ty $(, $($rest:tt)*)? ]) => {
        $crate::__nv_define_routes_query_names!([ $($own,)* "#", ] [ $($($rest)*)? ])
    };
    ([ $($own:expr,)* ] [ #[nest] $f:ident : $ty:ty $(, $($rest:tt)*)? ]) => {
        $crate::route::__private::VariantNames {
            nested: ::core::option::Option::Some(&<$ty as $crate::Routable>::QUERY),
            ..$crate::__nv_define_routes_query_names!([ $($own,)* ] [ $($($rest)*)? ])
        }
    };
    ($own:tt [ $f:ident : $ty:ty $(, $($rest:tt)*)? ]) => {
        $crate::__nv_define_routes_query_names!($own [ $($($rest)*)? ])
    };
}

/// Validate omitted defaults using the matching variant's parser and default value.
#[doc(hidden)]
#[macro_export]
macro_rules! __nv_query_default {
    ($s:ident, $n:ident, $v:ident, $key:ident, $raw:ident, []) => {};
    ($s:ident, $n:ident, $v:ident, $key:ident, $raw:ident, [ #[doc = $doc:expr] $($rest:tt)* ]) => {
        $crate::__nv_query_default!($s, $n, $v, $key, $raw, [ $($rest)* ]);
    };
    ($s:ident, $n:ident, $v:ident, $key:ident, $raw:ident, [
        #[query($($name:literal,)? default)] $f:ident : $ty:ty $(, $($rest:tt)*)?
    ]) => {
        if $key == $crate::__nv_query_default!(@name $f $($name)?) {
            return $raw.parse::<$ty>().is_ok_and(|val| val == <$ty as ::core::default::Default>::default());
        }
        $crate::__nv_query_default!($s, $n, $v, $key, $raw, [ $($($rest)*)? ]);
    };
    (@name $f:ident $name:literal) => { $name };
    (@name $f:ident) => { ::core::stringify!($f) };
    ($s:ident, $n:ident, $v:ident, $key:ident, $raw:ident, [
        #[nest] $f:ident : $ty:ty $(, $($rest:tt)*)?
    ]) => {
        if let $n::$v { $f: child, .. } = $s {
            if $crate::Routable::is_query_default(child, $key, $raw) { return true; }
        }
        $crate::__nv_query_default!($s, $n, $v, $key, $raw, [ $($($rest)*)? ]);
    };
    ($s:ident, $n:ident, $v:ident, $key:ident, $raw:ident, [
        $(#[$attr:meta])? $f:ident : $ty:ty $(, $($rest:tt)*)?
    ]) => {
        $crate::__nv_query_default!($s, $n, $v, $key, $raw, [ $($($rest)*)? ]);
    };
}
