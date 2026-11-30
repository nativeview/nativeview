# `nve-scaffold`

Renders a new capability module under `packages/modules/<cap>/` for `nve new module`
([design/backend-slimming.md](../../../docs/design/backend-slimming.md) §3.3). Templates live in
`templates/` and are embedded with `include_str!`, so the CLI and the
`[INV:module-scaffold-roundtrip]` guard render exactly the same bytes.

- `plan_module(repo_root, &ModuleRequest)` validates the capability name and leaf set, then returns
  every new file plus the edited root `Cargo.toml` (sorted `members` and workspace dependencies) and
  `docs/quality-audit.md` (an L0 row). Nothing is written.
- `ModulePlan::write(root)` writes the plan under any root (the repository, or a probe directory);
  new files are created exclusively and never overwrite existing ones.
- `--spec direct` adds `spec/<cap>.nve.rs`, its `build.rs` and `[package.metadata.nve] swift_target`,
  from which `nve codegen abi` discovers the spec without a registration list.
- Rust leaves (`web`, `skia`) register a table system against the backend's table registry; host
  leaves (`apple`, `android`, `cxx`, `dart`) implement the generated `Hybrid<Cap>Host` and so need
  `--spec direct`.

```rust
use nve_scaffold::{Leaf, ModuleRequest};

let request = ModuleRequest::new("ambient-light", "Ambient light sensor readings", vec![Leaf::Web], false);
assert_eq!(request.leaves, [Leaf::Web]);
```
