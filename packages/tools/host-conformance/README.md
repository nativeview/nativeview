# nativeview-host-conformance

The single host conformance spec ([INV:host-conformance-single-source],
[docs/design/archive/host-conformance.md](../../../docs/design/archive/host-conformance.md)).

One list of cases (`cases()`): a scene built with the production `NodeStore`, served to each host
as `NV02` frames by a replay app, input steps, and expected observations. Geometry is computed by
the reference layout; behaviour is declared once.

- Rust hosts implement `Probe` and call `run`, which returns a `Report`.
- `nv codegen abi` renders the same cases, probe interface and loop for the C++ and Java hosts.
- `SKIPS` lists each host's skipped cases with a reason; `SKIP_CEILING` and
  `PENDING_RUNNER_CEILING` only shrink.
