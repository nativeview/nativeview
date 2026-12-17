# io.github.nativeview.host (Java)

Zero-dependency Java 11 runtime (`io.github.nativeview.host`) for Android and the JVM. It holds the static half of
every Java / Kotlin host binding.

| Class | Contents |
|---|---|
| `Xxh64`, `Key64` | Canonical XXH64 (unsigned 64-bit in a `long`), bit-identical to Rust `nativeview-hash`, plus `Key64` halves |
| `BinReader`, `BinWriter`, `BinTag`, `BinCodecException`, `Utf8` | Bounds-checked LE primitives, the `NvBinValue` format, strict UTF-8 |
| `FieldKind`, `OptEncoding`, `FieldSpec`, `Length`, `GridLine`, `Rgba`, `TableReader` | Reusable, allocation-free word-table reader over direct `ByteBuffer`s (including optional, inherited, 64-bit, and grid-line fields) |
| `SceneReader`, `SceneException` | Reusable `NvSceneView` frame reader over JNI direct buffers (32 B `NvNodeRow`s, 16 B `NvLayoutRect`s, text/children slabs, dirty/removed deltas, published tables, `scene_epoch`, `dirty_resources`). `attach` validates schema, slab sizes, dirty indexes, and table slots once before mutating (a rejected frame leaves the reader detached); the packed `attach(long[] header, ByteBuffer[] slabs)` takes a whole frame in one JNI crossing (`H_*` / `S_*` layout). Pooled, allocation-free in steady state. |
| `NativeRuntime`, `RuntimeSurface`, `EventRingWriter`, `EventRingReader` | JNI binding of `libnv_runtime` (implemented by `packages/core/host-java/jni`; every call returns a non-negative `STATUS_*`, values via out arrays), the owner-thread surface (frame consumer, re-entrancy guard: in-frame `send` / `scrollBy` are deferred past scene release, structural calls throw, reader detached before release), and the allocation-free `NV0V` v2 64-byte `NvEvent` writer & ingress-validated reader (byte-checked against the Rust golden `EventRingVectors`) |
| `SceneSemantics`, `AndroidKeys` | Shared host semantics: node kind from table presence, pressability, inherited `nv.typography` (cycle-capped ancestor walk); Android key codes → W3C `key` / `code` |
| `WindowEvents` | `NV_SERVICE_WINDOW` push payloads shared by the Android Views and Compose hosts: keyboard / safe-area insets and the host environment (`encodeHostEnvironment`; `reportHostEnvironment` reports a toolkit plus a `SlotRegistry`'s `tableKeys()` now and on every new key) |
| `HybridRuntime` | `HybridStatus`, `HostStatus`, `HybridException`, `checkSchema`, `DynamicValue`, `directBuffer` |

Generated Kotlin / Java hybrid clients (`nv codegen hybrid --target kotlin`) import this runtime and
never copy it: structs encode through `BinWriter` (`beginMap` / `end`) and decode through `BinReader`
(`beginMap` / `beginArray` return a `ReadMark` that bounds every read until `end(mark)`, which also
rejects unread entries);
JNI arguments cross as `BinWriter.toDirectBuffer()` / `HybridRuntime.directBuffer` (capacity == size,
little-endian), `NvValue` fields as `DynamicValue` (`read` validates, `writeTo` appends without a
copy), and every result is checked with `BinReader.expectEnd()`.

- Strings are encoded straight into the writer's buffer, and so is the input to `Xxh64.constId` /
  `Hasher.updateUtf8`. A lone surrogate is rejected with `INVALID_UTF8`; it is never replaced with `?`.
- `FieldSpec` rejects invalid specs at construction. Its checks subtract instead of add, so `int`
  overflow cannot slip a spec through.
- Container marks are `long` values carrying the writer's generation, so `end` rejects a stale or
  already-closed mark.
- A rejected or oversized write leaves no bytes.
- Validation does not allocate. The suite proves this with the thread allocation counter.

`attach` sets the passed buffers to little-endian and reads relative to their current position.

## Generated data

`nv codegen abi` writes `io.github.nativeview.host.generated.{NvAbi,NvTables,NvRuntimeAbi}` (`NvTables` carries every field's named values, e.g. `Values.InteractionEventSet.PRESS`, `Values.TextAlign.CENTER`) and the test-only `HashVectors` / `EventRingVectors` (gitignored). `GeneratedTest` and `EventRingTest` check them against this runtime.

## Verify

`scripts/host-runtimes.sh java` runs this suite. `scripts/check-all.sh` runs it too (`--only host-java` for this one alone).

```bash
O=$(mktemp -d) && javac --release 11 -Xlint:all -Werror -d "$O" $(find packages/core/host-java/src -name '*.java') \
  && java -cp "$O" io.github.nativeview.host.HostTestMain
# or, with Gradle 8 on JDK 17/21 (the suite is a plain main, so it runs offline):
packages/backends/compose/gradlew -p packages/core/host-java --offline check
```

Consumers wire the package in with `includeBuild("../../packages/core/host-java")` (Gradle) or by
adding `packages/core/host-java/src/main/java` to the `javac` source path.
