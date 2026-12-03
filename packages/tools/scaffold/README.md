# `nve-scaffold`

`plan_scene_fact(repo_root, &SceneFactRequest)` / `nve new scene-fact <name> --shape
scalar|per-node:<max> --doc …` declares a scene fact ([INV:scene-facts-registered]): a
`scene_facts!` registry entry, its arm in the runtime publisher's `source` match and a
`LaidOutScene` derivation stub (`scene/fact_<name>.rs`); host accessors come from
`nve codegen abi`. Written all or nothing, like modules.

Renders a new capability module under `packages/modules/<cap>/` for `nve new module`
([design/backend-slimming.md](../../../docs/design/backend-slimming.md) §3.3). Templates live in
`templates/` and are embedded with `include_str!`, so the CLI and the
`[INV:module-scaffold-roundtrip]` guard render exactly the same bytes.

- `plan_module(repo_root, &ModuleRequest)` validates the capability name and leaf set, then returns
  every new file plus the edited root `Cargo.toml` (sorted `members` and workspace dependencies) and
  `docs/progress.json` (a canonical L0 module entry). Nothing is written.
- `ModulePlan::write(root)` writes the plan under any root (the repository, or a probe directory);
  new files are created exclusively and never overwrite existing ones.
- `--spec direct` adds `src/spec.rs` (`#[nve_hybrid_macros::nve_hybrid_spec]`) and
  `[package.metadata.nve] swift_target`, from which `nve codegen abi` discovers the spec without a
  registration list (native OS leaves add `build.rs` for `cc`).
- Rust leaves (`web`, `skia`) register a table system against the backend's table registry; host
  leaves (`apple`, `android`, `cxx`, `dart`) implement the generated `Hybrid<Cap>Host` and so need
  `--spec direct`.

```rust
use nve_scaffold::{Leaf, ModuleRequest};

let request = ModuleRequest::new("ambient-light", "Ambient light sensor readings", vec![Leaf::Web], false);
assert_eq!(request.leaves, [Leaf::Web]);
```
