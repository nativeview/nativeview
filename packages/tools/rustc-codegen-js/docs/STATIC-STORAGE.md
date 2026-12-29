# JavaScript storage and startup

## Erasing typed values

The compiler diagnoses casts from word storage to JavaScript-resident values at the application
cast. This includes generic pointer `cast` calls, inline fields such as `Option<Rc<T>>`, and
intermediate byte pointers whose local origin is a word buffer. A bare allocator result also has
type `*mut u8`, so that type alone is insufficient evidence of inline storage.

Use a typed box for the value. Store the handle returned by
`Box::into_raw(Box::new(value)).cast::<()>()` and pair it with the original type's destructor.
Recover the box with `Box::from_raw(handle.cast::<T>())` exactly once, after its last borrow.
The compiled example in `examples/core-tests/43_erased_box.rs` exercises replacement and drop.

## Measuring static byte initialization

`examples/startup/resources.rs` embeds `docs/CONTRACT.md` and a 64 KiB empty buffer. Build the fixture
with `scripts/compile_core.sh` on each revision using the same options. Preserve each revision's
`build/shim.js` alongside the emitted program, then run
`node scripts/startup.mjs old-shim.js old.js new-shim.js new.js`. The harness alternates the
order of 31 pairs of fresh Node processes under `--jitless`, checks identical stdout, and reports
raw and Brotli sizes. It reports median wall and process CPU times for compilation,
initialization plus entry, and the total. It excludes file reads and Node startup. The measurements cover static resources. UI hydration needs a separate workload.

## Measuring split modules

Save each version's emitted modules and ES module shim in a directory of their own.
For the two-island fixture, use the directory prepared by `scripts/run-chunks.sh`.

```sh
node scripts/startup.mjs --esm before after a.js b.js shared.js main.js
node scripts/startup.mjs --split before after nativeview_docs_site.js shared.js chunk_docs_progress.js
node scripts/startup.mjs --split before after nativeview_docs_site.js shared.js chunk_docs_benchmarks.js
```

List the modules reachable from the entry, with the entry last. The harness includes
`shim.js` automatically. The split mode expects the primary module first, initializes its
wasm-bindgen bindings, and checks that the route registered. Compilation includes linking.
Evaluation includes the entry module's top-level code. This measures module startup only.
The script reports each file's raw and Brotli sizes separately so a shared dependency
can be counted once across routes.
