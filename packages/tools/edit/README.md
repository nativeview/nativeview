<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-edit`

[![crates.io](https://img.shields.io/crates/v/nativeview-edit.svg)](https://crates.io/crates/nativeview-edit)
[![docs.rs](https://docs.rs/nativeview-edit/badge.svg)](https://docs.rs/nativeview-edit)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-edit) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/tools/edit)

Edits of Rust source for tools: DevTools, Studio, and coding agents.

- An [`Edit`](https://docs.rs/nativeview-edit/latest/nativeview_edit/?search=Edit) says what changes at a place (a class, a text, an input), and only the bytes of that
  value change. Comments and formatting stay.
- A [`Document`](https://docs.rs/nativeview-edit/latest/nativeview_edit/?search=Document) is one source file while an app built from it runs. It finds a place of the
  running app again after the text changed.
- A [`Project`](https://docs.rs/nativeview-edit/latest/nativeview_edit/?search=Project) holds tracked [`Document`](https://docs.rs/nativeview-edit/latest/nativeview_edit/?search=Document)s keyed by path, applies atomic multi-file edits, and
  keeps a single unified cross-file undo/redo history.
- [`live_edits`](https://docs.rs/nativeview-edit/latest/nativeview_edit/?search=live_edits) compares the source an app was built from with the source of now, and says what
  the app has to show without a build.
- [`read`](https://docs.rs/nativeview-edit/latest/nativeview_edit/?search=read) says what stands at a place, and which value somebody can type over.
- [`params`](https://docs.rs/nativeview-edit/latest/nativeview_edit/?search=params) reads the inputs of a component from its `#[component]` function.

```rust
use std::path::Path;
use nativeview_edit::{Edit, Input, Project};

let path = Path::new("src/card.rs");
let source = "view! { Card(title: \"Plans\", class: \"p-4 gap-2\") } // main card";
let mut project = Project::new();
project.insert(path, source);
project.built(1);
// The running app reports lines and columns of build 1.
let column = |of: &str| source.find(of).unwrap() as u32 + 1;

let class = project.find(path, 1, 1, column("\"p-4")).unwrap();
project.edit(path, class, &[], &Edit::Classes { remove: vec!["p-4".into()], add: vec!["p-6".into()] })?;
let card = project.find(path, 1, 1, column("Card")).unwrap();
project.edit(path, card, &[], &Edit::Set { input: Input::Named("wide".into()), value: "true".into() })?;
assert_eq!(
    project.document(path).unwrap().text(),
    "view! { Card(title: \"Plans\", class: \"p-6 gap-2\", wide: true) } // main card"
);

project.undo();
project.undo();
assert_eq!(project.document(path).unwrap().text(), source);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
