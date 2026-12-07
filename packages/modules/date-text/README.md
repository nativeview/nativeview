<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-date-text`

[![crates.io](https://img.shields.io/crates/v/nativeview-date-text.svg)](https://crates.io/crates/nativeview-date-text)
[![docs.rs](https://docs.rs/nativeview-date-text/badge.svg)](https://docs.rs/nativeview-date-text)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-date-text) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/date-text)

Live date, countdown, stopwatch, and relative-time text nodes for **Native View Engine**.

`nativeview-date-text` defines the sparse [`DateText`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=DateText) (`nv.date_text`) table, [`DateTextMode`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=DateTextMode)
formatting styles, zero-allocation [`StackTextBuf`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=StackTextBuf) / [`DateText::format_into`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=DateText%3A%3Aformat_into) formatters, and
[`DateTextTickHook`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=DateTextTickHook) — a boundary-exact `FrameTickHook` that sleeps at 0% CPU between displayed
ticks and wakes only on the exact millisecond a visible string changes.

Most applications access this capability via the [`nativeview`](https://crates.io/crates/nativeview)
umbrella crate (`features = ["ui"]`), or depend on `nativeview-date-text` directly in custom
backends and SSR pipelines.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-date-text-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-date-text-light.svg">
  <img alt="nativeview-date-text Timer, Relative, and Formatted Date Styles" src="https://nativeview.org/assets/docs/module-date-text-light.svg">
</picture>

## Quick Start

Format countdowns and timestamps without heap allocations using [`StackTextBuf`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=StackTextBuf):

```rust
use nativeview_date_text::{write_iso8601_utc, DateText, DateTextMode, StackTextBuf};

let mut buf = StackTextBuf::new();
DateText::format_into(1_000, 1_095, DateTextMode::BoundedCountdown, "0:00", 1_030, &mut buf);
assert_eq!(buf.as_str(), "1:05");

buf.clear();
write_iso8601_utc(1_709_215_509, &mut buf);
assert_eq!(buf.as_str(), "2024-02-29T14:05:09Z");
```

## Key Types

- [`DateText`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=DateText) / [`DateTextValue`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=DateTextValue) / [`DateTextRef`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=DateTextRef) / [`DateTextMut`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=DateTextMut) — Sparse `nv.date_text` node table.
- [`DateTextMode`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=DateTextMode) — Timer, bounded countdown, relative duration, signed offset, UTC time, or UTC date.
- [`StackTextBuf`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=StackTextBuf) — 64-byte stack-allocated `core::fmt::Write` buffer for zero-alloc formatting.
- [`DateTextTickHook`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=DateTextTickHook) — Exact-boundary `FrameTickHook` that dirties only rows whose output changed.
- [`utc_components`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=utc_components) / [`write_iso8601_utc`](https://docs.rs/nativeview-date-text/latest/nativeview_date_text/?search=write_iso8601_utc) — Exact Howard Hinnant civil-calendar UTC helpers.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
