# `nativeview-structurizer`

Rebuilds structured control flow (blocks, loops, switches) from an arbitrary control-flow graph.

`structure` takes a `Cfg` of basic blocks and produces a `Flow` tree (loops, labeled blocks, conditionals, and switches) that the JavaScript codegen backend emits directly.

Implements a relooper algorithm with decision-tree lowering for multi-way branches.

## Entry Points

- `Cfg`: input basic-block control-flow graph.
- `structure`: transforms a `Cfg` into a structured `Flow` tree.
