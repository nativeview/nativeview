<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-style-live`

[![crates.io](https://img.shields.io/crates/v/nativeview-style-live.svg)](https://crates.io/crates/nativeview-style-live)
[![docs.rs](https://docs.rs/nativeview-style-live/badge.svg)](https://docs.rs/nativeview-style-live)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-style-live) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/style-live)

Styles that change in an app that runs, without a compiler.

`tw!` and `class: ".."` become Rust code when an app is built, so an app knows nothing about
class names. When somebody edits a class, `nv` translates it with the code the macros use, and
sends the result as a [`Expr`](https://docs.rs/nativeview-style-live/latest/nativeview_style_live/?search=Expr) program. The app calls the same `TypedStyle` builders by name, with
its own theme, platform and direction. The result is therefore what the next build will show.

The same goes for the values of elements (`Node(width: Length::percent(50.0))`) and for texts.

- `compile` (tools): [`class_program`](https://docs.rs/nativeview-style-live/latest/nativeview_style_live/?search=class_program), [`call_program`](https://docs.rs/nativeview-style-live/latest/nativeview_style_live/?search=call_program) and [`value_program`](https://docs.rs/nativeview-style-live/latest/nativeview_style_live/?search=value_program) turn source into an
  [`Expr`](https://docs.rs/nativeview-style-live/latest/nativeview_style_live/?search=Expr).
- `run` (apps, development builds only): [`Expr::apply`](https://docs.rs/nativeview-style-live/latest/nativeview_style_live/?search=Expr%3A%3Aapply) and [`Expr::value`](https://docs.rs/nativeview-style-live/latest/nativeview_style_live/?search=Expr%3A%3Avalue) carry it out.
- An [`Edit`](https://docs.rs/nativeview-style-live/latest/nativeview_style_live/?search=Edit) says at which place of the source something else stands now.

```rust
use nativeview_codec::{NvDecode, NvEncode};
use nativeview_style::{StyleEnv, ThemeValues, TypedStyle};
use nativeview_style_live::{class_program, Expr};

let sent = class_program("opacity-50").unwrap().encode_to_vec().unwrap();
let program = Expr::decode_exact(&sent).unwrap();
let style = program
    .apply(TypedStyle::new(), &ThemeValues::default(), &StyleEnv::default())
    .unwrap();
assert_eq!(style, TypedStyle::new().opacity(0.5));
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
