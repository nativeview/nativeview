# Delegate brief lines

Every implementation brief (see `AGENTS.md`, *Delegation & landing*) includes:

> **Placement:** new capability logic → module leaf via an extension point (see [design/backend-slimming.md](design/backend-slimming.md) §3.2); shared policy → `packages/core` + scene fact / Direct-FFI / generated constants. Backend or host edits beyond rendering/glue need a reviewed `BACKEND_SUBMODULES` entry with justification (`packages/tools/arch-invariants/src/placement/`); no hand-copied constants in hosts. A slice that moves code out lowers the LOC ceilings and deletes its `Pending` / baseline rows in the same commit.
