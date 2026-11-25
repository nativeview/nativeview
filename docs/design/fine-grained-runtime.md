# Design: an NVE-native compiled fine-grained runtime (wasm size roadmap, stage 6)

Status: **proposal for discussion**. The prototype is on branch `t3/design-fine-grained-runtime`;
nothing is migrated. Background: [docs/research/wasm-size/README.md](../research/wasm-size/README.md)
(staged roadmap), [architecture.md](../research/wasm-size/architecture.md) (floors, rsx cost
model), [runtime.md](../research/wasm-size/runtime.md) (dioxus-core vs signal cores),
[boundary.md](../research/wasm-size/boundary.md) (raw boundary, `nve_dom.js`).

## Decisions (2026-11-25)

Stage 6 is **deferred**: stages 2–3 land first; this prototype branch stays the reference.
When it starts, these decisions hold:

| Question (§11) | Decision | Why |
|---|---|---|
| 1. Replace the Dioxus API | **Not yet** | Revisit after stages 2–3 are measured on main |
| 2. Signal core A or B | **A, own core** | B costs +3–6 KB br (25–50 % of the counter), schedules through its own async executor instead of our CommandBuffer frame (we would still build the frame scheduler), hides arena keys that Tier-2 `signal_archive` needs as stable slot ids, and needs std (blocks stage 7). Adopt `reactive_graph`'s push-pull check/dirty colouring as the algorithm for glitch-free ordering, not the dependency |
| 3. `DefineTemplate`/`CloneTemplate` ABI | **Phase 1** | Every host decoder changes once, while only the counter uses the new runtime |
| 4. P2 per-template effect grouping | **Opt-in per template** | Fine-grained by default: fewest ops per change, which matters most for native hosts |
| 5. `view!` syntax | **Typed style props now** | `style: { width: px(w) }` and typed `Component {}` props; no string style syntax, compile-time checked |
| 6. Glitch-free ordering | **Before porting studio** | Studio's derived state (filters, memos, CRDT) needs it; build it in phases 1–2 |

## 1. Summary

**Recommendation: option A.** Build our own small runtime (`nve-reactive`) and our own
`view!` macro, keeping an rsx-compatible syntax. Migrate one app at a time, never mixing
runtimes inside one surface, and delete `nve-dioxus` and every Dioxus dependency at the end.

The prototype measures:

| Counter, same UI | wasm br | + loader JS br | total br | imports |
|---|---:|---:|---:|---:|
| fine-grained (`examples/counter-fg`), stable rustc | 12,380 | 3,492 (`nve_dom.js`) | **15,872** | 0 |
| fine-grained, nightly `build.sh` flags | 8,277 | 3,492 | **11,769** | 0 |
| Dioxus counter, raw boundary (boundary track) | — | — | 105,304 | 0 |
| Dioxus counter, stages 1–2, nightly (runtime track) | 81,628 | 5,473 | 87,101 | — |
| roadmap estimate for stage 6 | | | 15–25 KB *est.* | |
| `no_std` floor (`floor-rs`) | 629 | 396 | 1,025 | 1 |

The fine-grained counter comes in **below** the roadmap estimate for stage 6, and the same UI
under Dioxus is **7.4×** larger (87.1 → 11.8 KB, both nightly). The runtime is about 2,800 lines
across three crates.

- **Equivalence with the Dioxus counter:** frame-0 layout is identical in the headless
  mirror, with 9 nodes instead of 13.
- **Fine-grained updates:** a press writes exactly one `SetText` op.
- **Browser check:** headless Chrome clicks with the unchanged `nve_dom.js` pass on both builds.
- **Dev tooling:** Tier-1 template hot patching (through the same compiler the macro uses) and
  Tier-2 state preservation work.
- **Real code:** a real studio panel (the `Cmd+K` palette) was ported onto the real
  `WorkspaceState`.

**Where the bytes go:** the win is the fixed cost. Per construct, the generated code costs
about the same as Dioxus (§7), so studio lands near the roadmap's ~70 KB total, not near the
counter's ratio. Two compiler optimizations measured from the probes would cut the
per-construct cost further (§7.3).

## 2. Problem

Today's measured sizes (brotli, wasm + JS):

- **Counter:** 260 KB in the full shell, 87 KB after stages 1–2. The app itself is 1 % of the counter build.
- **Studio:** 184.9 KB after stage 2, about 140 KB after stage 3, about 120–125 KB after stage 4 *(est.)*.

After stage 3, **dioxus-core and its monomorphisations make up about 60 % of what is left**:

- **The VDOM runtime:** dioxus-core alone has a 46.5 KB br floor (patched, isolated probe).
  Fine-grained signal cores cost 6.5 KB (sycamore-reactive) and 9.6 KB (reactive_graph).
- **The writer:** nve-dioxus's `WriteMutations` writer adds 24.7 KB raw. It walks each
  template and re-parses its static style strings on every instantiation.
- **Runtime style parsing:** studio has 244 interpolated `style:` strings (76 % of all style
  strings). Each one is a `format!` at render time, then a runtime `;`/`:` split plus
  `f32::from_str` (`apply_typed_attr_with_raw`).
- **Diffing:** Dioxus re-runs components and diffs their dynamic nodes. NVE's CommandBuffer
  already *is* the retained-mode op stream a fine-grained renderer emits, so diffing is
  redundant work.

Native hosts pay for the same VDOM: every host consumes the CommandBuffer the Rust side emits,
so they are slowed by the same work.

## 3. Requirements

| # | Requirement | Prototype status |
|---|---|---|
| R1 | Frames stay `NVE1` CommandBuffers of the existing op kinds, for every host (web, Skia, Fabric/C++, Apple, Android, headless) | **met**: same opcodes, decoded by `nve_abi::CommandDecoder`, applied by the headless/web backends unchanged |
| R2 | wasm and native from the same code | **met**: counter is native `NveApp` + raw wasm exports |
| R3 | SSR and hydration | SSR **met** (WebBackend `render_html` of frame 0). Hydration: node ids are deterministic (sequential per mount), so `data-nve-id` adoption works as for Dioxus. Not implemented |
| R4 | Tier-1 NVP1 hot patching of static template literals | **met** for static text, static style/layout/raw props, and the static base of nodes with dynamic styles. Interpolated text literals: §6.8 |
| R5 | Tier-2 state preservation via signal slots | **met** with `persisted(key, init)` and the `NVS1` snapshot. The production version reuses the `NVE_SIG1` archive + WAL |
| R6 | Keyed lists | **met**: key reuse, reactive index, 500-row shuffle test |
| R7 | Async / suspense used by the examples | none used: no `spawn`, `use_future`, `use_resource` or `Suspense` in `examples/`, `nve-ui`, `nve-router` or `nve-docs`. Resources are a later addition (§6.9) |
| R8 | Router | not ported. `nve-router` core is framework-agnostic; `dioxus_ui.rs` (562 lines) needs context (§6.9) |
| R9 | Events: press, long press, scroll, text, focus/blur, layout, custom (`keydown` NK1, `submit`) | **met**: static `SetEventMask` in templates, zero-copy EventRing decode |
| R10 | Focus / IME | unchanged: host-owned. A controlled `value:` slot re-emits only when the value changes, so an echo of the typed text does not reset the caret |
| R11 | Accessibility | unchanged: `accessibility_*` / `aria*` raw props pass through. Canonical key mapping must move to `nve-components` (§9) |
| R12 | `nve-engine` stays framework-agnostic | **met**: `nve-reactive` depends on `nve-abi` only |

## 4. Prior art (what each design does)

- **SolidJS** (dom-expressions compiler) hoists static markup into a `template()` once per
  module, clones it per instance, and wraps each dynamic expression in an `effect` or
  `insert`. Components run once
  ([babel-plugin-jsx-dom-expressions](https://github.com/ryansolid/babel-plugin-jsx-dom-expressions),
  [npm output sample](https://www.npmjs.com/package/babel-plugin-jsx-dom-expressions)).
  **Our template = Solid's template, and our slot = Solid's effect.**
- **Svelte 5 (runes)** compiles state to signals (`$.source`/`$.state`). Static HTML becomes a
  hoisted `$.template`, and **one `$.template_effect` updates all dynamic parts of a template**
  ([sveltejs/svelte#11974](https://github.com/sveltejs/svelte/issues/11974),
  [Compile Svelte 5 in your head](https://lihautan.com/compile-svelte-5-in-your-head)). That
  grouping is optimisation P2 below.
- **Leptos 0.7+** has two layers. `reactive_graph` is a fine-grained graph based on
  Reactively, with ownership handling cleanup and arena allocation. `tachys` is a statically
  typed view tree, generic over renderers
  ([leptos::reactive](https://docs.rs/leptos/latest/leptos/reactive/index.html),
  [leptos::tachys](https://docs.rs/leptos/latest/leptos/tachys/index.html)). Measured:
  33.7 KB br for our counter (architecture.md).
- **Sycamore 0.9:** `create_signal`/`create_memo`, a `view!` that "wraps any complex
  expression in a closure", and `map_keyed`
  ([View DSL](https://sycamore.dev/book/guide/view-dsl),
  [sycamore_reactive](https://sycamore-rs.netlify.app/api/sycamore_reactive/index.html)).
  The core measures 6.5 KB br (runtime.md).
- **Dioxus** splits each `rsx!` into a static `Template` plus dynamic nodes, and diffs only the
  dynamic ones ([templates-diffing](https://dioxuslabs.com/blog/templates-diffing/)). It is
  still component re-render + VDOM diff. RSX hot reload covers markup only; Rust hot-patching
  is a separate mechanism (Subsecond)
  ([0.7 hot reload](https://dioxuslabs.com/learn/0.7/essentials/ui/hotreload/)).
- **Floem:** "the view tree is constructed only once", and updates flow through closures
  ([docs.rs/floem](https://docs.rs/floem/latest/floem/),
  [get started](https://docs.floem.dev/introduction/get-started)). It is the same model as
  ours, native-only.
- **Xilem/Masonry:** a short-lived view tree is rebuilt and diffed against the previous one,
  then applied to a retained widget tree; memoisation skips unchanged subtrees
  ([Xilem architecture](https://raphlinus.github.io/rust/gui/2022/05/07/ui-architecture.html)).
  It is a diffing design: smaller than a VDOM, but not run-once.
- **Blitz** is Dioxus Native's HTML/CSS renderer (Stylo + Taffy + Vello). It sits on the
  renderer side, not the reactivity side ([DioxusLabs/blitz](https://github.com/DioxusLabs/blitz)).
  There is an experimental Leptos-on-Blitz spike
  ([DioxusLabs/leptos#1](https://github.com/DioxusLabs/leptos/pull/1)): the renderer and the
  reactive core are separable, which is what NVE already does with the CommandBuffer.

## 5. Options

### A. Own runtime + own `view!` macro (prototype, recommended)

The design is §6.

| Aspect | Assessment |
|---|---|
| **Size** | Measured: counter 11.8 KB br total (nightly), 15.9 KB stable. Studio estimate in §8 |
| **Effort** | XL. The prototype is about 2,800 lines and passes 26 tests. Still to build for production: context API, component props syntax, router UI, nve-ui (29 components), studio (33 `rsx!` blocks, 13 k lines incl. state), nve-docs, dev-server Tier-1 path, hydration. About 4–6 focused weeks for the whole migration *(est.)* |
| **Risk** | Medium. The runtime semantics are well known (Solid/Sycamore). Our own risks are glitch-freedom (§6.2) and ownership bugs, so the leak and dispose tests are part of the design |
| **What we gain** | Exact control of monomorphisation (§7.2 found and fixed a 2.6× per-construct regression in one change). The macro, the template table, hot patching and CommandBuffer encoding are one design. `no_std` path to stage 7 |
| **What we lose** | Dioxus ecosystem (we use none beyond core/signals/router glue), `dx` tooling (fmt, LSP), Subsecond function hot-patching, hooks familiarity |

### B. Existing reactive core (`reactive_graph` or `sycamore-reactive`) + our compiler/renderer

| Aspect | Assessment |
|---|---|
| **Size** | The core alone is 6.5 KB (sycamore) / 9.6 KB (reactive_graph) br, measured with std on stable (runtime.md). Our whole counter wasm is 8.3 KB br nightly, runtime + allocator + app. B lands at about +3–6 KB br over A for the counter *(est.)* and the same per-construct code |
| **Effort** | Saves the reactive core, about 600 of the 2,800 lines. Everything NVE-specific stays: compiler, templates, slots, regions, events, hot patching, persisted slots |
| **Risk** | Integration risk. reactive_graph is `Send + Sync` (Arc/RwLock), executor-aware (`any_spawner`) and tied to the Leptos release cadence. sycamore-reactive is single-threaded, which fits, but scope disposal must also free *our* nodes, handlers and regions, so we would wrap its owners. Neither offers frame batching (effects run synchronously on `set`), so we would add a scheduler on top |
| **What we gain** | Battle-tested glitch-free push-pull memos, async resources (reactive_graph), and a community |
| **What we lose** | Control of generic code size; a third-party upgrade path in the hot loop |

Option B is viable as a fallback: the prototype's `signal.rs` is the only file it would
replace.

### C. Keep dioxus-core, bypass its diff for static templates

Dioxus already skips static template parts: the diff only walks dynamic nodes, so there is
nothing left to "bypass" there. What C can still do:

- **Pre-encoded templates and compile-time styles** (roadmap stage 4). The `view!` compiler's
  style module could be fed by `rsx!`'s `Template` statics (§6.3). Estimate: −2 KB br counter,
  −4 to −11 KB br studio (architecture.md #6/#7).
- **Fine-grained text/attribute slots** in place of component re-render. This needs
  dioxus-signals subscribers to target a slot instead of a scope, which means forking
  `dioxus-core`'s `ReactiveContext`, scheduler and `WriteMutations` contract. That fork *is*
  option A, with the VDOM still linked.

**Ceiling:** stage 4. The counter stays at about 75–80 KB br and studio at about
145–150 KB br; the 46.5 KB br VDOM floor stays. C is a good **interim** step (it ships before
any migration) but does not reach stage 6.

### D. Do nothing beyond stages 1–5

Counter about 75 KB, studio about 105–120 KB initial *(est.)*. No API change.

## 6. Design (option A, as prototyped)

### 6.1 Crates

| Crate | Role | Deps |
|---|---|---|
| `crates/nve-reactive` | Runtime: signals, memos, effects, scopes, templates, regions, slots, events, Tier-2 store, Tier-1 registry (`dev` feature), `Surface`, `export_web!` | `nve-abi`, `nve-view-macro` |
| `crates/nve-view-compiler` | `view!` parser + template extraction + codegen. Also `compile_source(file, src)` for the dev server | `nve-abi`, `nve-components`, syn |
| `crates/nve-view-macro` | Proc macro: `call_site()` file/line/column + `expand` | compiler |

### 6.2 Reactive core ([signal.rs](../../crates/nve-reactive/src/signal.rs), [rt.rs](../../crates/nve-reactive/src/rt.rs))

- **Handles and storage.** `Signal<T>` is a `Copy` handle `(slot, generation)` into a
  thread-local slab. Values live as `Rc<RefCell<T>>` behind `dyn Any`, so user code never runs
  while the runtime is borrowed. A stale handle (from a disposed scope) is detected by its
  generation.
- **Frame batching.** `set` only queues dependents, and `flush` runs inside
  `Surface::render`. N writes in one handler cost one effect run each, and the frame model
  becomes the scheduler.
- **Memos.** A memo propagates only when its value changes (`!=`). Reading a queued memo
  pulls it first, so a handler that writes and then reads a memo sees the fresh value (tested).
- **Static slots are free.** An effect that reads no signal on its first run is discarded,
  Solid-style, and costs no runtime memory.
- **Ownership.** Scopes own signals, effects, template instances (node ranges), handlers,
  parent slots and regions. Disposal runs in reverse order and writes a `RemoveNode` for each
  node. Tests show zero leaks after 50 mount/unmount cycles and after branch switching.
- **Known limitation.** Glitch-freedom relies on FIFO + memo pull, not on height-ordered
  push-pull: a consumer can run twice in one flush when two of its memo inputs change. This
  is correct but not minimal. Add topological heights if profiling shows it matters
  (reactive_graph does colouring).

### 6.3 Templates: compile-time extraction ([codegen.rs](../../crates/nve-view-compiler/src/codegen.rs))

Each `view!` root, `if` branch and `for` row becomes one `Template`:

```rust
static __T: Template = Template { id: 0x…, nodes: 9, emit: …, bytes: b"\x01\0\0\0\0\x01\0…" };
let __b = __rt::instantiate(&__T);           // copy bytes[..emit] into the frame, ids += __b
__rt::text(__b + 4, move |__o| { __o.push_str("Count: "); TextPart::write_text(&(count), __o); });
__rt::on(__b + 6, 1 /*Press*/, "", move |_| count += 1);
View::from_parts(vec![Part::node(__b + 0)])
```

- **Template bytes.** They are ordinary `NVE1` ops (`CreateNode` …, then props, then
  `SetChildren`) with local node ids `0..n`, encoded by `nve_abi::CommandBufferBuilder` at
  macro time. Instantiation is a memcpy plus id relocation (`Frame::fragment`). No tree walk
  and no attribute parsing run at runtime.
- **Static styles** are parsed at macro time with `nve_components::apply_typed_attr_with_raw`
  (the parser the Dioxus path runs at runtime), so both paths agree byte for byte. Only
  non-default `SetLayout`/`SetStyle` are emitted. Non-ABI declarations (`font-weight`, …)
  become static `SetRawProp`s.
- **Dynamic styles.** `width: {w}px`, `background-color: {c}`, `padding: {p}px` and the like
  compile to typed field writes on a `StylePatch` at payload offsets. The offsets are pinned
  against the `nve_abi` encoder by a unit test. The static base payload of such a node is
  stored after `emit` (records), so the slot starts from it and Tier-1 can patch it.
  Unsupported interpolations (`flex-direction: {d}`, `{a}{b}`, `em`) are compile errors.
  Accepted values: numbers (`IntoF32`), `Color` / `"#rrggbb[aa]"` (`IntoColor`), and signals
  and memos of those.
- **Text collapsing.** `text { "…" }` carries its text itself: one node instead of Dioxus's
  two (9 vs 13 nodes for the counter, same layout).
- **Template ids** are FNV-1a of `file:line:column:ordinal`. The macro gets them from
  `proc_macro::Span::call_site()`; the dev server gets them from syn span locations, with the
  same result (tested).

### 6.4 Dynamic slots ([slots.rs](../../crates/nve-reactive/src/slots.rs))

| Construct | Generated | Runtime op |
|---|---|---|
| `"Count: {count}"` (text) | `text(node, move \|o\| …)` | `SetText` when the string changes |
| `value: "{q}"`, `test_id: "row-{i}"`, `onx: expr` | `raw(node, key, …)` / `on(node, kind, name, f)` | `SetRawProp` string; handler table |
| `style: "… {x}px …"` | `style(node, &T, layout_rec, style_rec, move \|s\| s.dim(0, 1, x))` | `SetLayout` and/or `SetStyle`, only the half that changed |

Interpolations are `TextPart` (integers via a 20-line itoa, no `core::fmt`; `&str`, `String`,
`Signal<T>`, `Memo<T>`). A plain expression is evaluated once. Reactivity comes from reading a
signal or memo inside it, as in Sycamore and Solid.

### 6.5 Control flow ([control.rs](../../crates/nve-reactive/src/control.rs), [view.rs](../../crates/nve-reactive/src/view.rs))

- **`if / else if / else`** becomes `show(cond -> branch index, build)`. A branch is rebuilt
  only when the index changes. The old branch scope is disposed with its nodes, effects and
  handlers.
- **`for pat in src { … }`** becomes `each(src, key, row)`.
  - **Sources:** `Signal<Vec<T>>`, `Memo<Vec<T>>`, a closure, or a plain `Vec`.
  - **Keys:** the row root's `key:` (an expression, or an interpolated literal that is
    hashed). Without one, the item itself is the key.
  - **Index:** `for (i, x) in src.enumerate()` binds `i` to the row's reactive
    `Signal<usize>`. It is updated in place when rows move, so no row is rebuilt (tested).
- **No LIS in wasm.** `SetChildren` replaces a parent's whole child list on every host, and
  hosts already plan minimal moves: `nve-backend-web/src/reconcile.rs` does head/tail
  trimming + LIS, preserving focus, IME and scroll. The keyed region only reuses rows by key
  (O(n) for near-ordered updates: each lookup starts after the previous hit) and writes one
  `SetChildren`. A 500-row reverse emits zero creates and removes.
- **Parents with regions.** A parent element whose children include regions keeps a parent
  slot. A changed region re-flattens the parent's parts, and the frame gets one
  `SetChildren` per dirty parent.
- **`{expr}` children.** A `View` (component call) is embedded; a `move || View` closure
  becomes a dynamic region.

### 6.6 Components and hooks

Components are plain functions returning `View`, and they **run once**. Hooks map as follows:

| Dioxus | fine-grained | Note |
|---|---|---|
| `use_signal(\|\| v)` | `signal(v)` | same `+=`, `.set`, `.get`/`.with` |
| `use_memo(f)` | `memo(f)` | change cut-off, pull on read |
| `use_effect(f)` | `effect(f)` | |
| `use_hook(\|\| x)` | `let x = …;` | the body runs once |
| `provide_context` / `use_context` (router, nve-ui theme/focus/toast/tabs) | `provide(v)` / `use_context::<T>()` on the owner chain | **to build** (about 40 lines) |
| component re-render on prop change | props are `Signal`/`Memo`/closures; plain values are constants | Sycamore's `MaybeDyn` is the model |
| `#[component] fn Foo(a: T)` + `Foo { a: x }` | `fn foo(a: T) -> View` + `{foo(x)}` | `Foo { … }` sugar to build |
| `spawn` / `use_future` / `use_resource` | not used in the examples | add `resource()` when needed |
| `Arc<Mutex<State>>` + `version` signal (studio) | `Signal<State>` + memos per projection | palette port, §8 |

Friction (the same as Leptos and Sycamore): closures are `move + 'static`, so non-`Copy`
captures used in two slots need a clone or a memo. Borrowed render-time data (`&[Item]`
parameters) becomes signals or memos.

### 6.7 Events ([event.rs](../../crates/nve-reactive/src/event.rs))

The `on*` attribute name decides the event mask, which is static in the template:

- `onpress` / `onclick` → Press;
- `onchange` / `oninput` → TextChange;
- `onkeydown`, `onsubmit` and `onfoo` → Custom, filtered by name (`on` prefix ignored).

Handlers live in a slab keyed by node and are freed with their scope; handlers of removed
nodes never run (tested). The EventRing (`nve_abi::encode_events` format) is decoded
zero-copy. `Event::key()` decodes NK1 without allocating. A truncated or corrupt ring stops
at the first bad record (tested at every cut point).

### 6.8 Hot reload

- **Tier 1** ([hot.rs](../../crates/nve-reactive/src/hot.rs)). The dev server runs
  `nve_view_compiler::compile_source` on the saved file and ships changed
  `(id, nodes, emit, bytes)`.
  - **Acceptance:** the runtime accepts a patch when its `CreateNode`/`SetChildren` ops are
    byte-identical; otherwise the dev server falls back to Tier 2.
  - **Live instances:** they get the new static ops (relocated), their effects re-run (style
    slots re-read the patched base), and new instances use the new bytes.
  - **Compared with today:** this replaces both `nve-cli/src/rsx_diff` (a second parser) and
    the string-based `TemplatePatch` matching by `test_id`/path/old text.
  - **Not yet:** literals inside interpolated text (`"Count: {n}"`). The fix is to store
    those literal segments in the template's record area, as is already done for style bases.
- **Tier 2.** `persisted(key, init)` signals are snapshotted by slot id (FNV-1a of the key).
  `Surface::remount` rebuilds into the same host tree without orphaned nodes (tested). The
  production version moves nve-dioxus's `NVE_SIG1` archive + WAL into a framework-agnostic
  crate and uses it.
- **Lost:** Subsecond's function-level Rust patching (it lives in Dioxus's `dx` tooling).
  Tier 2 (150–400 ms dylib swap) covers that case today.

### 6.9 Not in the prototype

- context API;
- `Component { … }` sugar;
- resources/async;
- hydration adoption;
- format specs in interpolations (compile error today);
- node-id reuse (ids are monotonic u32);
- const folding of `SCREAMING_CASE` theme tokens (§7.3);
- the router UI.

## 7. Size per construct

Method ([probe.py](../research/wasm-size/fine-grained/probe.py), `examples/fg-probe`): one
instance of every construct is the baseline, then 60 extra copies of one construct are added.
The marginal cost is the delta / 60. Bytes are wasm after strip. The Dioxus column is
architecture.md §2 (60-copy probes on today's stack, raw / br).

### 7.1 Results

| Construct (one instance) | Dioxus raw / br | fine-grained raw / br, stable | fine-grained raw / br, nightly |
|---|---:|---:|---:|
| Static node pair (view + text, static styles) | 204 / 18 | 298 / 25.8 | 299 / 24.3 |
| Dynamic text `"v {n}"` | 180 / 18 | 226 / 25.8 | 226 / 26.9 |
| Interpolated style `"width: 1px; background-color: {c};"` | 251 / 37 | 277 / 25.9 | 278 / 23.4 |
| `if cond { view { … } }` | 314 / 36 | 411 / 33.8 | 409 / 33.8 |
| Event handler `onpress: move \|_\| …` | 500 / 41 | 189 / 22.4 | 166 / 21.8 |
| Keyed `for` | 526 / 42 | 684 / 50.1 | 665 / 50.7 |
| Component with a prop | 744 / 100 | 226 / 25.6 | 226 / 27.3 |
| *Fixed: runtime + allocator + raw boundary + one of each construct (wasm only)* | Dioxus counter on the raw boundary: ≈ 101 KB br wasm | 15.3 KB br | 11.0 KB br |

Handlers, components and interpolated styles are cheaper. Static markup, dynamic text, `if`
and `for` cost 20–45 % more raw bytes per instance, at the same brotli size.

### 7.2 Monomorphisation fix

The first probe run showed `if` at 631 B raw per instance, keyed `for` at 1,761 B and
dynamic text at 416 B. Whole runtime bodies (`show`, `each`, `string_slot`) were
monomorphised per closure type.

The fix is a rule for the runtime: every generic entry point only boxes its closure and calls a
non-generic core (`each` adapts the item type through a shared slot vector). It cut those
costs to 411 / 684 / 226 B. **This rule is a design invariant for the production runtime, and
the probe belongs in CI.**

### 7.3 Where the remaining per-construct bytes are, and the two fixes

- **P1: sparse template encoding.** A static node pair is about 208 B of template data and
  about 90 B of code. `SetLayout` is 82 B even when only `padding` is set. Fix: an ABI
  addition `DefineTemplate(id, sparse ops)` + `CloneTemplate(id, base)`. The host caches the
  decoded template (on web, a `<template>` + `cloneNode`, as in Solid and Svelte); a
  per-instance frame shrinks from about 130 B/node to about 9 B/instance. Estimate: −40–60 %
  of static-pair bytes in wasm and most of the frame-0 CommandBuffer on every host. Needs
  every host decoder (nve-codegen owns the tables).
- **P2: one effect per template** (Svelte 5 `template_effect`). Today each dynamic slot is a
  closure + vtable + `Box` (about 120–150 B of code). Grouping a template's slots into one
  effect, with per-slot last-value caches in the runtime, removes N−1 closures per template.
  The cost: all slots of a template recompute when any of their dependencies change; each
  still emits only when its output changed. Estimate: dynamic text and interpolated style
  drop to about 100–150 B raw.
- **P3: const folding of theme tokens.** `{PANEL_BG}` is a slot that runs once and is
  dropped, but its code ships. With typed tokens (`const PANEL_BG: Color`) the macro can
  emit a `const` evaluation into the template bytes. Studio uses tokens in most of its 244
  interpolated styles.

## 8. Studio estimate and the palette port

**Palette port** ([studio-palette-fg](../../examples/studio-palette-fg/src/lib.rs)). The
Dioxus panel is 17 elements, 1 keyed `for`, 2 `if`s, 4 handlers and about 20 interpolated
styles; it ported 1:1 in markup. The real `WorkspaceState`, `filter_palette_items`,
`dispatch_keydown` and the action methods are reused unchanged.

- **Store:** `Signal<WorkspaceState>` plus 10 memos (query, visible rows, count, selection,
  accent, tint, xray, radii).
- **Rows:** keyed by `category/label`. Selection highlight reads `selected == idx`, so a
  keystroke or arrow key restyles exactly the affected rows (tests: ArrowDown = 1 create +
  1 remove for the `Enter` badge + 5 style ops; typing reuses surviving rows).
- **Size:** the palette's own code is **4.7 KB raw**. The construct cost model puts the
  Dioxus version at about 11 KB raw.
- **Why the standalone build is 80 KB br:** it is dominated by `nve-studio-workspace`'s
  dependency graph, not by the palette. dioxus-core→subsecond pulls wasm-bindgen describe
  exports and js_sys (30 KB raw), plus serde_json (10.8 KB) and nve_interop. This is the
  boundary track's subsecond finding, and the migration removes it.

**Studio projection** (nightly, raw boundary):

| Step | br | Basis |
|---|---:|---|
| Studio after stages 1–4 | ≈ 120–125 KB | roadmap *est.* |
| − dioxus-core VDOM floor | −46.5 KB | runtime.md, measured in isolation, patched |
| − nve-dioxus writer + typed-attr parser + float codec in the style path | ≈ −8–12 KB | runtime/architecture attribution *est.* |
| + nve-reactive core (counter wasm minus app, incl. dlmalloc) | ≈ +7 KB | measured |
| UI constructs (320 elements, about 147 dynamic text/raw, 244 interpolated styles, about 90–225 `if`, 71 handlers, 80 `for`) | about ±0 on br, +10–15 % raw | §7 |
| **Stage 6 total** | **≈ 65–75 KB** | matches the roadmap's 70–80 |
| with P1 + P2 + P3 | ≈ 55–65 KB *(est.)* | |
| initial download with per-panel split | ≈ 40–50 KB *(est.)* | |

## 9. Single-source follow-ups found by the prototype

Each of these is duplicated today in the prototype and must move before production:

1. **`nve_abi` no_std wire module.** Add a fragment append with relocation
   (`CommandBufferBuilder::extend_fragment`) and a zero-copy `EventRingReader`. The prototype's
   `frame.rs` and `event.rs` duplicate about 150 lines of `nve_abi` encoding to stay
   zero-allocation; they are cross-checked by decoding every frame with `CommandDecoder` in
   tests.
2. **`canonical_a11y_attr_key`** moves from nve-dioxus to `nve-components`, next to
   `canonical_raw_style_key`, so both frontends share it.
3. **The `NVE_SIG1` signal archive** moves from `nve-dioxus/src/signal_archive` to a
   framework-agnostic crate (it has no Dioxus dependency).
4. **`nve_dom.js`** (boundary branch) is vendored here only for measurement; it lands with
   stage 3.

## 10. Migration plan

**Coexistence happens at the app (surface) boundary.** `NveApp` and the CommandBuffer are
framework-agnostic, so a Dioxus app and a fine-grained app run side by side in every host with
no glue. Mixing both runtimes inside one surface is not worth building: node-id spaces and
event routing would have to be shared. Each app moves as a whole, and nothing else needs a
coexistence layer.

| Phase | Work | Gate |
|---|---|---|
| 0 | §9 items 1–3. Land stage 3 (raw boundary) if not done | ABI codegen check, host suites |
| 1 | Land `nve-reactive` + `nve-view-compiler` + `nve-view-macro`. Add context API and `Component {}` sugar. Replace `examples/counter` by counter-fg and delete the old one. `nve dev` Tier-1 via `compile_source`; delete `rsx_diff` once nothing uses rsx | counter e2e on every host, probe in CI |
| 2 | `nve-ui` (29 components: theme, focus scope, toast and tabs contexts) | nve-ui tests ported |
| 3 | `nve-router` UI layer (`dioxus_ui.rs`), with navigator and outlet as contexts | router tests |
| 4 | `examples/studio-workspace`: the state layer stays, then 14 `ui_*.rs` files in the palette pattern (one store signal + memos). One branch, panel by panel, switched when all compile. Then P1–P3 | studio e2e, byte-identical DOM scenario from the boundary track, size budget |
| 5 | `nve-docs` + `examples/nve-docs-site` (nve-mdx is already framework-agnostic) | docs e2e |
| 6 | Delete `nve-dioxus`, every `dioxus-*` dependency, the subsecond/anyhow patches and the web-shell Dioxus paths | `cargo tree` has no dioxus |

**Why not big-bang:** each phase lands green on its own, and phases 2–5 can run in parallel
worktrees once phase 1 is in (disjoint crates). Total *(est.)*: phases 0–1 about 1 week,
2–3 about 1 week, 4 about 2 weeks, 5–6 a few days.

## 11. Open questions for discussion

1. **Accept losing the Dioxus API?** That means rsx! hooks semantics, `dx` fmt/LSP, Subsecond
   and Dioxus docs familiarity, in exchange for about 7× on small apps and about 45–55 KB br
   on studio.
2. **A or B?** The prototype's core is small; B buys async resources and maturity for about
   +3–6 KB br and less control.
3. **P1 is an ABI change** (`DefineTemplate`/`CloneTemplate`) touching every host decoder.
   Should it be done in phase 1 or after the migration?
4. **P2 grouping** trades update granularity for code size. Should it be the default, or
   opt-in per template?
5. **Should `view!` keep the rsx name and syntax for porting comfort?** Or should it break
   further: typed style props (`style: { width: px(w) }`) and `Component {}` props.
6. **Glitch-freedom:** is FIFO + memo pull good enough for now, or should height ordering be
   built before studio?

## 12. Reproduce

```bash
cargo test -p nve-reactive -p nve-view-compiler -p nve-example-counter-fg -p nve-studio-palette-fg
docs/research/wasm-size/fine-grained/measure.sh nve-example-counter-fg nve_example_counter_fg nightly   # or stable
node docs/research/wasm-size/fine-grained/browser-check.mjs <out dir printed above>
python3 docs/research/wasm-size/fine-grained/probe.py      # per-construct table (16 wasm builds)
```
