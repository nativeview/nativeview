<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-search`

[![crates.io](https://img.shields.io/crates/v/nativeview-search.svg)](https://crates.io/crates/nativeview-search)
[![docs.rs](https://docs.rs/nativeview-search/badge.svg)](https://docs.rs/nativeview-search)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-search) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/search)

Full-text search and faceted filters over data an app already holds: no server, no I/O, no dependencies.

- [`Index`](https://docs.rs/nativeview-search/latest/nativeview_search/?search=Index) finds documents by words in weighted fields. It ignores case and accents (`Koenig` finds
  `König`), completes the last word while somebody types, looks inside compound words, and tolerates typing
  errors in words it does not know.
- [`Matcher`](https://docs.rs/nativeview-search/latest/nativeview_search/?search=Matcher) says which parts of any text a query matched, for highlighting, and [`excerpt`](https://docs.rs/nativeview-search/latest/nativeview_search/?search=excerpt) cuts the
  passage around them out of a long text.
- [`Facets`](https://docs.rs/nativeview-search/latest/nativeview_search/?search=Facets) narrows a set of documents by several groups of values and counts what each further value would
  leave.

## Quick Start

```rust
use nativeview_search::{Facets, Index, Selection};

let books = [("Emma", "Jane Austen", 1815), ("Émile Zola: Germinal", "Mining and a strike", 1885)];
let mut index = Index::builder(&[4.0, 1.0]);
for (title, about, _) in books {
    index.add(&[title, about]);
}
let index = index.build();

let results = index.search("emile");
assert_eq!(results.hits[0].document, 1);
assert_eq!(results.matcher.ranges("Émile Zola"), [0..6]);

// One group: before or after 1850.
let facets = Facets::builder(books.len()).group(2, |book| [usize::from(books[book].2 >= 1850)]).build();
let counts = facets.count(&results.documents(), &Selection::default());
assert_eq!(counts.of(0), [0, 1]);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
