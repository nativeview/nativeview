# `nativeview-test-support`

Shared, dev-only test tooling for the workspace.

- `alloc`: the one counting global allocator. A test or bench binary installs it with
  `nativeview_test_support::install_counting_allocator!();` and measures with `count_allocs`,
  `measure_allocs` (this thread) or `measure_process_allocs` (every thread); `AllocStats` reports
  allocations, bytes, net live bytes, peak live bytes and the largest request. Measuring without the
  allocator installed panics instead of reporting a false zero. To find the sites behind a nonzero
  count, `trace_allocs` returns one `std::backtrace::Backtrace` per allocation of the closure.
- `text` (feature `text`): the `NodeStore` text reader. `subtree_text(store, id, scope)` concatenates
  the `TextContent` of a subtree in tree order, `subtree_texts` returns each run, `test_id_text`
  reads the subtree under a `test_id`, `live_texts` lists every live node's text in slot order and
  `has_live_text` checks those for an exact match. `TextScope::All` reads every node, `Accessible`
  skips `aria-hidden` subtrees and `Visible` skips `display: none` subtrees.
- `skip`: canonical test-skip helper (`skip`, `skip_required_in_ci`, `require_env_var`,
  `SKIP_REPORT_ENV`). Enforces `NV_REQUIRE_<TOOL>` / `NV_REQUIRE_ALL` / `CI` and appends skipped
  tests to the `NV_SKIP_REPORT` TSV file summarized by `scripts/check-all.sh` and
  `scripts/test-affected.sh` (`[INV:no-silent-test-skips]`).
- `web_fixtures`: `<select>` base-value parity cases shared by the Web backend's hydration unit
  test and the `issues-probes` live Chrome probe.

```rust
nativeview_test_support::install_counting_allocator!();

let (v, allocs) = nativeview_test_support::count_allocs(|| vec![1u8; 16]);
assert_eq!((v.len(), allocs), (16, 1));
```
