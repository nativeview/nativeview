# `nativeview-reactive`

Pure, `!Send`, `NodeStore`-native Push-Pull fine-grained reactive kernel for NativeView.

## Architecture

- **Flat-Slab-First `StateSlab`** (`Signal<T: FlatState>`): Stores UI state directly inside a
  pointer-free, little-endian contiguous `SpanPool<u32>` / `SpanPool<u8>` slab with `#[repr(C)]`
  `SlotHeader` descriptors, inline 4-subscriber sets (`InlineSubSet`), verbatim dump with
  28-byte header + XXH64 checksum, zero-copy validate-and-adopt restore, schema-evolution
  tolerance, and pre-mount 3-way hot-reload merge (`SlabConflictPolicy::PreferLocal`).
- **Opt-Out Chunked Refcounted Slabs** (`LocalSignal<T>`, `StoredValue<T>`): Stable-address
  `CHUNK = 64` refcounted chunks with `Weak` free-list recycling, sound `ReadGuard<T>`
  (`pending_drop` deferred teardown), and first-class rehydration (`Rehydrate`, `use_local_from`).
- **Push-Pull `Memo<T>` & Two-Wave Ping-Pong Flush**: Glitch-free `Clean | Check | Dirty | Evaluating`
  memos with RAII `EvalGuard` recovery, deterministic `(scope_depth, creation_order)` wave
  ordering (`FlushMode::Manual | Auto`), `ReactiveStore` + `FieldSignal<F>`, and debug
  untracked-read diagnostics.
- **3-Phase Stack-Local Scope Disposal**: Re-entrancy-safe, panic-isolated scope teardown with
  `Callback<In, Out>`, typed context lookup, `on_cleanup`, and type-erased `on_node_cleanup`.
- **Scoped `!Send` Task Executor & Boundaries**: Indirect deduplicating `TaskWaker`, race-free
  `SurfaceWaker` (`poll_work` vs strictly arm-only `wait_for_work`), `ErrorContext` /
  `SuspenseContext` (`SuspendGuard`), and unified cross-surface `SharedAtom<T>` / `SharedSignal<T>`.
