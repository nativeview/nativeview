#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_parse_variant {
    ($name:ident, $variant:ident, $matched:ident, $query:ident, []) => {{
        let _ = (&$matched, &$query);
        ::core::option::Option::Some($name::$variant)
    }};
    ($name:ident, $variant:ident, $matched:ident, $query:ident, [ $($fields:tt)+ ]) => {{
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
    (self_val = $self_val:ident, name = $name:ident, arms [ $($arms:tt)* ], rest []) => {
        match *$self_val {
            $($arms)*
        }
    };
    (
        self_val = $self_val:ident, name = $name:ident, arms [ $($arms:tt)* ],
        rest [ arm { cfgs [ $(#[$cfg:meta])* ] variant [ $variant:ident ] pat [ $pat:literal ] fields [] } $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_emit_to_path! {
            self_val = $self_val,
            name = $name,
            arms [
                $($arms)*
                $(#[$cfg])*
                $name::$variant => $crate::route::__private::format_route_pattern(
                    $pat,
                    &[],
                    &$crate::QueryParams::new(),
                ),
            ],
            rest [ $($tail)* ]
        }
    };
    (
        self_val = $self_val:ident, name = $name:ident, arms [ $($arms:tt)* ],
        rest [ arm { cfgs [ $(#[$cfg:meta])* ] variant [ $variant:ident ] pat [ $pat:literal ] fields [ $($fields:tt)+ ] } $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_format_fields! {
            p = __params, q = __query,
            names [], stmts [], rest [ $($fields)+ ],
            cont {
                self_val = $self_val,
                name = $name,
                cfgs [ $(#[$cfg])* ],
                variant = $variant,
                pat = $pat,
                arms [ $($arms)* ],
                tail [ $($tail)* ]
            }
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_format_fields {
    (
        p = $p:ident, q = $q:ident,
        names [ $($f:ident),* ], stmts [ $($stmts:tt)* ], rest [],
        cont {
            self_val = $self_val:ident, name = $name:ident, cfgs [ $(#[$cfg:meta])* ], variant = $variant:ident, pat = $pat:literal,
            arms [ $($arms:tt)* ], tail [ $($tail:tt)* ]
        }
    ) => {
        $crate::__nv_define_routes_emit_to_path! {
            self_val = $self_val,
            name = $name,
            arms [
                $($arms)*
                $(#[$cfg])*
                $name::$variant { $(ref $f),* } => {
                    #[allow(unused_mut)]
                    let mut $p: ::std::vec::Vec<(&'static str, ::std::string::String)> =
                        ::std::vec::Vec::new();
                    #[allow(unused_mut)]
                    let mut $q = $crate::QueryParams::new();
                    $($stmts)*
                    $crate::route::__private::format_route_pattern($pat, &$p, &$q)
                },
            ],
            rest [ $($tail)* ]
        }
    };
    (
        p = $p:ident, q = $q:ident,
        names [ $($n:ident),* ], stmts [ $($stmts:tt)* ],
        rest [ #[query($qkey:literal)] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ],
        cont $cont:tt
    ) => {
        $crate::__nv_define_routes_format_fields! {
            p = $p, q = $q,
            names [ $($n,)* $f ],
            stmts [ $($stmts)* if let ::core::option::Option::Some(v) = $f { $q.push($qkey, ::std::string::ToString::to_string(v)); } ],
            rest [ $($($rest)*)? ],
            cont $cont
        }
    };
    (
        p = $p:ident, q = $q:ident,
        names [ $($n:ident),* ], stmts [ $($stmts:tt)* ],
        rest [ #[query($qkey:literal)] $f:ident : $ty:ty $(, $($rest:tt)*)? ],
        cont $cont:tt
    ) => {
        $crate::__nv_define_routes_format_fields! {
            p = $p, q = $q,
            names [ $($n,)* $f ],
            stmts [ $($stmts)* $q.push($qkey, ::std::string::ToString::to_string($f)); ],
            rest [ $($($rest)*)? ],
            cont $cont
        }
    };
    (
        p = $p:ident, q = $q:ident,
        names [ $($n:ident),* ], stmts [ $($stmts:tt)* ],
        rest [ #[query] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ],
        cont $cont:tt
    ) => {
        $crate::__nv_define_routes_format_fields! {
            p = $p, q = $q,
            names [ $($n,)* $f ],
            stmts [ $($stmts)* if let ::core::option::Option::Some(v) = $f { $q.push(::core::stringify!($f), ::std::string::ToString::to_string(v)); } ],
            rest [ $($($rest)*)? ],
            cont $cont
        }
    };
    (
        p = $p:ident, q = $q:ident,
        names [ $($n:ident),* ], stmts [ $($stmts:tt)* ],
        rest [ #[query] $f:ident : $ty:ty $(, $($rest:tt)*)? ],
        cont $cont:tt
    ) => {
        $crate::__nv_define_routes_format_fields! {
            p = $p, q = $q,
            names [ $($n,)* $f ],
            stmts [ $($stmts)* $q.push(::core::stringify!($f), ::std::string::ToString::to_string($f)); ],
            rest [ $($($rest)*)? ],
            cont $cont
        }
    };
    (
        p = $p:ident, q = $q:ident,
        names [ $($n:ident),* ], stmts [ $($stmts:tt)* ],
        rest [ #[fragment] $f:ident : Option<$inner:ty> $(, $($rest:tt)*)? ],
        cont $cont:tt
    ) => {
        $crate::__nv_define_routes_format_fields! {
            p = $p, q = $q,
            names [ $($n,)* $f ],
            stmts [ $($stmts)* if let ::core::option::Option::Some(v) = $f { $q.set_fragment(::core::option::Option::Some(::std::string::ToString::to_string(v))); } ],
            rest [ $($($rest)*)? ],
            cont $cont
        }
    };
    (
        p = $p:ident, q = $q:ident,
        names [ $($n:ident),* ], stmts [ $($stmts:tt)* ],
        rest [ $f:ident : $ty:ty $(, $($rest:tt)*)? ],
        cont $cont:tt
    ) => {
        $crate::__nv_define_routes_format_fields! {
            p = $p, q = $q,
            names [ $($n,)* $f ],
            stmts [ $($stmts)* $p.push((::core::stringify!($f), ::std::string::ToString::to_string($f))); ],
            rest [ $($($rest)*)? ],
            cont $cont
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_emit_title {
    (self_val = $self_val:ident, name = $name:ident, arms [ $($arms:tt)* ], rest []) => {
        match *$self_val {
            $($arms)*
        }
    };
    (
        self_val = $self_val:ident, name = $name:ident, arms [ $($arms:tt)* ],
        rest [ arm { cfgs [ $(#[$cfg:meta])* ] variant [ $variant:ident ] title [ $title:literal ] fields [] } $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_emit_title! {
            self_val = $self_val, name = $name,
            arms [ $($arms)* $(#[$cfg])* $name::$variant => ::core::option::Option::Some($title), ],
            rest [ $($tail)* ]
        }
    };
    (
        self_val = $self_val:ident, name = $name:ident, arms [ $($arms:tt)* ],
        rest [ arm { cfgs [ $(#[$cfg:meta])* ] variant [ $variant:ident ] title [] fields [] } $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_emit_title! {
            self_val = $self_val, name = $name,
            arms [ $($arms)* $(#[$cfg])* $name::$variant => ::core::option::Option::None, ],
            rest [ $($tail)* ]
        }
    };
    (
        self_val = $self_val:ident, name = $name:ident, arms [ $($arms:tt)* ],
        rest [ arm { cfgs [ $(#[$cfg:meta])* ] variant [ $variant:ident ] title [ $title:literal ] fields [ $($fields:tt)+ ] } $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_emit_title! {
            self_val = $self_val, name = $name,
            arms [ $($arms)* $(#[$cfg])* $name::$variant { .. } => ::core::option::Option::Some($title), ],
            rest [ $($tail)* ]
        }
    };
    (
        self_val = $self_val:ident, name = $name:ident, arms [ $($arms:tt)* ],
        rest [ arm { cfgs [ $(#[$cfg:meta])* ] variant [ $variant:ident ] title [] fields [ $($fields:tt)+ ] } $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_emit_title! {
            self_val = $self_val, name = $name,
            arms [ $($arms)* $(#[$cfg])* $name::$variant { .. } => ::core::option::Option::None, ],
            rest [ $($tail)* ]
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __nv_define_routes_emit_pattern {
    (self_val = $self_val:ident, name = $name:ident, arms [ $($arms:tt)* ], rest []) => {
        match *$self_val {
            $($arms)*
        }
    };
    (
        self_val = $self_val:ident, name = $name:ident, arms [ $($arms:tt)* ],
        rest [ arm { cfgs [ $(#[$cfg:meta])* ] variant [ $variant:ident ] pat [ $pat:literal ] fields [] } $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_emit_pattern! {
            self_val = $self_val, name = $name,
            arms [ $($arms)* $(#[$cfg])* $name::$variant => ::core::option::Option::Some($pat), ],
            rest [ $($tail)* ]
        }
    };
    (
        self_val = $self_val:ident, name = $name:ident, arms [ $($arms:tt)* ],
        rest [ arm { cfgs [ $(#[$cfg:meta])* ] variant [ $variant:ident ] pat [ $pat:literal ] fields [ $($fields:tt)+ ] } $($tail:tt)* ]
    ) => {
        $crate::__nv_define_routes_emit_pattern! {
            self_val = $self_val, name = $name,
            arms [ $($arms)* $(#[$cfg])* $name::$variant { .. } => ::core::option::Option::Some($pat), ],
            rest [ $($tail)* ]
        }
    };
}
