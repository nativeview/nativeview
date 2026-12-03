# `nve-progress-schema`

Shared schema, canonical serializer, rollup helpers, and repository-parity validators for
`docs/progress.json` and `docs/progress-history.jsonl` (`[INV:progress-ssot-synced]`).

Consumed by `nve-scaffold`, `nve-arch-invariants`, `nve-cli` (`nve progress`), and docs site
build tooling so the JSON single source of truth has one type definition across the workspace.

```rust
use nve_progress_schema::{Level, LevelCounts};

let mut counts = LevelCounts::default();
counts.add(Level::L1);
counts.add(Level::L2);
assert_eq!(counts.total(), 2);
assert_eq!(counts.l2, 1);
```
