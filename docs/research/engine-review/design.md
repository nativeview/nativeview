# What deserves to survive a redesign?

The [assessment](README.md) records the cases behind these recommendations. These proposals have no implementation status.

## Map of the system under review

The workspace has 271 packages and 2,028 distinct directed internal normal-dependency pairs in `cargo metadata --no-deps --format-version 1`. This includes optional and target-specific edges. Of those packages 168 live under modules, 31 under core and 29 under framework. ABI, store and tables have 184, 182 and 147 direct consumers respectively. The facade reaches 160 packages across possible feature combinations. These numbers say where a change can propagate. They say little about the cost of a particular binary and omit native build graphs.

In the last 300 commits ending at 9ea977c8b, matching touched paths to every containing Cargo package directory gives a median of two packages. Twelve commits touched at least ten, including web feature surgery in 98f140474 and layout gating in 7de97fc8e. Nested package roots can both match. CLI appeared in 56, docs site in 39 and web backend in 37. The sample includes a concentrated web effort and 121 subjects containing `fix(`. A subject count cannot measure defect rate. The evidence argues for investing in feature-boundary testing and against a wholesale crate merger based on repository size.

### Where a change travels

1. An OS control may hold a value newer than the app. Web composition handlers in packages/modules/text-input/web/src/events.rs lines 160–222 feed the synchronization logic in sync.rs. The Java controlled input adapter independently tracks local edits. These histories can disagree with identical visible text.
2. In packages/core/runtime/src/input/dispatch.rs, focus synchronization and normalized event processing distinguish fast dispatch from default-action processing. An application callback can reach signals through the current reactive runtime. The signal slot and active owner need to agree before a write. Reactive batching and flush waves in packages/core/reactive/src/effect.rs have a different job from native event acknowledgement.
3. The frame commit in packages/core/runtime/src/publish/commit.rs bounds feedback to four layout passes, carries changes forward and defers further invalidation after publication. This bound is worth preserving. One completed publication cannot promise every feedback loop has settled.
4. Publication tracks store changes, view invalidation and scene epochs in publish/mod.rs. Visual shadow restoration in publish/shadow.rs lines 211–226 copies rows. A borrowed scene crossing the ABI can avoid a copy while preparation still moves data. Document the lifetime and byte movement separately at each boundary.
5. The host can issue work long after that frame. A queued accessibility action must refer to the same logical target at execution. A new frame by itself need not invalidate an action. A replacement scene can.

This is a source map of representative paths. Each host need not pass through every step. Instrument one edit with the originating owner, edit sequence, invalidation, layout passes, publish epoch and actual presentation timestamp. First use the existing reactive devtools hooks and frame metrics. Measure whether the trace explains a delayed character before adding a new tracing system.

## Three different kinds of identity

The most useful unification is a set of laws with separate implementations.

| Question | Existing boundary | Rule to test |
|---|---|---|
| Which object owns this operation? | Reactive runtime, scene, live activity | Replacing the owner must make an old command harmless, even if a local ID matches |
| Which operation did this response acknowledge? | Text edit, reset, selection | Repeated payloads never establish causality. Explicit commands and echoes need distinguishable intent |
| Which history may be forgotten? | Outbox, persisted snapshot | For a fixed clock, folding after compaction equals folding the original log for every valid continuation |

A generation counter, an edit acknowledgement and a durable prefix are different kinds of evidence. A single global counter would entangle unrelated lifetimes. Apply the smallest relevant evidence at the last responsible operation. Preserve a local slot inside a runtime, an epoch across an asynchronous scene boundary and a settled watermark in a durable log.

A useful reference for tree identity is [Compose lifecycle](https://developer.android.com/develop/ui/compose/lifecycle), which explains why reordering keyed items should preserve effects. [React's state model](https://react.dev/learn/preserving-and-resetting-state) explains why changing a key can deliberately reset state. Neither answers which runtime owns a handle. Test both dimensions by moving a keyed editor within a window, then replacing the entire window while an old callback remains queued. The first preserves the draft. The second must reject that callback.

## Competing designs and their cost

| Direction | Strongest case | Cost or disqualifying evidence | Decision experiment |
|---|---|---|---|
| Minimal semantic kernel | Shared owner and lifecycle laws eliminate repeated mistakes | A generic global object registry introduces synchronization and obscures native lifetimes | Compare explicit public owner tokens with scoped Rust handles on nested runtimes, callbacks and snapshot restore |
| Compiler-led UI | Resolve macro paths, static dependencies and diagnostics early | Dynamic plugins and hot editing can invalidate compiled assumptions | Compile the same external component under renamed facade and direct imports, then change one expression and measure edit latency |
| Native-owned interaction | IME, accessibility and system behavior naturally live with the OS | Some platforms lack a control or expose different events | Replay reset, edit and cancellation histories in a native field and a custom renderer, compare final state and selection |
| Shared incremental graph | A trace can connect state, dirty layout and painting | Replacing specialized caches adds dependency tracking and feedback cycles | Count visited nodes and duplicate work for one edited row before changing scheduling |
| Composable libraries | A customer can adopt one capability in an existing app | Independent versions make implicit release coupling costly | Compile an external capability consumer with no renderer and measure dependency closure under actual features |
| Smaller maintained product | Fewer promises make user outcomes easier to verify | Removing backends prematurely loses options without evidence of actual cost | Track sustained repair work and independent usage by backend before retiring anything |

[Flutter's architecture](https://docs.flutter.dev/resources/inside-flutter) separates elements from render objects and avoids revisiting clean subtrees. It provides a reason to keep one source of semantic truth while allowing distinct derived structures. Preserve NodeStore and generated ABI for now. Compare a native subtree, a flattened accessibility subtree and a virtualized viewport before deciding that every representation must have identical topology.

## What to remove, retain and add

- **Remove** implicit macro dependency assumptions, nullable owned CoreFoundation values and test fixture selection by file existence. Each has a concrete failure. Reuse Cargo artifact information and the existing macro support module.
- **Retain** the typed local representation, generated bindings, bounded feedback loop, batch list operations and independent application tests. Prefer owner checks at boundaries over making every local table entry larger. Measure the cost before imposing an eight-byte limit on handles that escape the owner.
- **Share selectively** live progress validation and Android delivery after specifying ownership. Keep widget state reduction and notification scheduling separate. Avoid adding another registry or lifecycle framework to express a distinction between scoped and package-wide cancellation.
- **Add** a small corpus of externally observable traces. Keep expected outcomes independent of the schema generator. The text tests currently agree with each other while disagreeing with documented command intent.
- **Reconsider** universal feature parity as a single boolean. Record per target whether a feature is native, adapted, unavailable or unverified, plus the user-visible differences. [WAI-ARIA](https://www.w3.org/TR/wai-aria-1.2/) favors native semantics where available. A working native control cannot establish that a generic disclosure exposes equivalent semantics.
- **Keep web behavior independently testable.** The Issues suite exercises strict CSP, out-of-order slots and a no-script response. It cannot establish browser history, focus or typed text restoration during hydration. [MDN](https://developer.mozilla.org/en-US/docs/Web/API/Element/compositionend_event) documents both completion and cancellation. The existing web selection tests distinguish them. Extend this distinction across hosts before sharing an echo algorithm.

## Prioritized decisions

1. **Protect existing user data and process integrity.** Fix the CoreText owner, outbox prefix and reactive owner. For widgets, include a persisted pending entry followed by more operations than the deduplication window. Decide how to recover already-written snapshots whose discarded log entries cannot be reconstructed. Do not promise repair of missing history.
2. **Make an external build the release criterion.** Generate and consume a fresh app from the actual registry, run an edit, resolve again after a sibling release and retain both graphs. Include an older app upgrading. Distinguish shipping a corrected cohort from maintaining a permanent legacy API.
3. **Settle command semantics with application authors.** Decide whether a bumped text generation can ever be an echo. Favor explicit replacement as documented. Verify cancellation of composition, repeating values, rapid selection changes and app rejection of input. Confirm Windows delivery across replacement before calling it a reproduced defect.
4. **Dogfood one demanding screen.** A paginated conversation with a keyed editor, pending upload and activity update exercises all three identity laws. Start with 100,000 rows, prepend a page during IME input, reorder the edited row, replace the scene, restart and deliver an old acknowledgement. Check anchor, draft, pending count and action target. Repeat with a screen reader and mixed RTL text. Include web back/forward navigation and a late hydration response. Require independent observed outcomes on each host.
5. **Use that screen to choose further investment.** Measure input-to-present distributions, allocations, working set after repeated navigation, cold start, edit-to-visible time and accessibility task completion. Compare the same interaction against a native implementation. Expand into editor and grid workloads only where they probe a new constraint such as multiple windows or two-axis selection.

## Engineering process

Keep fast landing and make the post-landing verifier explain the exact consumer graph, test artifact and host used. The evidence supports improving reproducibility. It does not isolate a causal effect of landing policy, file ceilings or agent count. Reviewers should attempt to invalidate a specific claim by varying an independent input such as owner, queue delay, lockfile, platform or operation order. Give release confidence to an observable result with a recorded environment. Keep maturity grades descriptive.

A useful next product decision is whether the flagship workflow is embedding a screen or owning an entire application. Embedding exposes ownership, packaging and coexistence fastest. Full application ownership adds navigation, restoration and multi-window demands. The first three priorities remain the same for either choice.
