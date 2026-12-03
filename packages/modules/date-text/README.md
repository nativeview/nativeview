# `nve-date-text`

Pure-spec capability crate for live timers, bounded countdowns, relative durations, and UTC
date/time displays: the `DateText` (`nve.date_text`) sparse `NveTable` and `DateTextMode` enum.

## Role & API

- `DateText { start_epoch_s: i64, target_epoch_s: i64, mode: DateTextMode, fallback: Str }`
  publishes flat word-table rows read uniformly by Web, Skia, Apple, Android, and Windows hosts.
- `DateTextMode` (`Timer`, `BoundedCountdown`, `Relative`, `Time`, `Date`, `Offset`) maps 1:1
  to native widget timers (SwiftUI `Text(timerInterval:countsDown:)`, Android `Chronometer`, etc.).
- `DateTextRef::format_at(now_epoch_s, buf)` and `DateText::format_into(...)` provide a
  deterministic, zero-allocation pure-Rust formatter plus ISO-8601 UTC helpers (`write_iso8601_utc`).

## Invariants

- Pure specification crate with zero backend, Dioxus, `nve-ui`, or platform dependencies.
- `BoundedCountdown` clamps strictly at `0:00` once `now_epoch_s >= target_epoch_s`.
- Leaf backend adapters live in `web/` (`nve-date-text-web`) and `skia/` (`nve-date-text-skia`).

## Verification

```bash
cargo test -p nve-date-text -p nve-date-text-web -p nve-date-text-skia
```
