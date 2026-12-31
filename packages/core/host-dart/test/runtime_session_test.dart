// Native `libnv_runtime` FFI suite: `dart run --enable-asserts test/runtime_session_test.dart`.
//
// Loads `libnv_runtime`, the kitchen-sink app module, and the echo fixture app
// (`NV_RUNTIME_LIB` / `NV_KITCHEN_SINK_LIB` / `NV_HOST_FIXTURE_APP_LIB`, else `<repo>/target/debug`;
// build with `cargo build -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink -p nativeview-host-fixtures`).
import 'dart:convert' show jsonEncode;
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'src/box_shape_ffi_suite.dart';
import 'src/check.dart';
import 'src/leaf_measure_ffi_suite.dart';
import 'src/paragraph_measure_ffi_suite.dart';
import 'src/router_transport_ffi_suite.dart';
import 'src/runtime_ingress_suite.dart';
import 'src/shown_width.dart';

String _lib(String env, String stem) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty) {
    return fromEnv;
  }
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) {
      final path = '${dir.path}/target/debug/$name';
      if (File(path).existsSync()) {
        return path;
      }
      break;
    }
  }
  throw StateError(
      '$name not found: set $env or run `cargo build -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink -p nativeview-host-fixtures`');
}

void _expectStatus(Check c, NvRuntimeStatus status, void Function() body, String what) {
  final e = c.throwsA<RuntimeException>(body, what);
  if (e != null) {
    c.eq(e.status, status, '$what status');
    c.that(e.message.isNotEmpty, '$what carries last_error text');
  }
}

/// `ScrollAxes` discriminants (`packages/core/tables/src/tables/scroll.rs`).
const int _axesHorizontal = 1, _axesBoth = 2, _axesNone = 3;

/// `(liveNodes, textNodes, firstText, maxShownRight, maxBottom, interactive index)` of the scene; the
/// interactive node is the first event target whose center lies inside [viewportHeight].
(int, int, String, double, double, int) _summarize(SceneReader s, {double viewportHeight = 600}) {
  final text = s.findTable(TextTable.key);
  final interaction = s.findTable(InteractionTable.key);
  var live = 0, texts = 0, interactive = -1;
  var first = '';
  var bottom = 0.0;
  final scroll = s.findTable(ScrollTable.key);
  final laidOut = <LaidOutNode>[];
  final stack = <(int, int)>[(rootNodeId, -1)];
  while (stack.isNotEmpty) {
    final (i, parent) = stack.removeLast();
    if (!s.isLive(i)) {
      continue;
    }
    live++;
    final r = s.x(i) + s.width(i), b = s.y(i) + s.height(i);
    final scrollRow = s.rowOf(scroll, i);
    final axes = scrollRow < 0 ? _axesNone : scroll!.enumValue(scrollRow, ScrollTable.axes);
    laidOut.add((parent: parent, right: r, scrollsSideways: axes == _axesHorizontal || axes == _axesBoth));
    final position = laidOut.length - 1;
    bottom = b > bottom ? b : bottom;
    final row = s.rowOf(text, i);
    if (row >= 0) {
      texts++;
      if (first.isEmpty) {
        first = s.str(text!, row, TextTable.text);
      }
    }
    final ir = s.rowOf(interaction, i);
    final cy = s.y(i) + s.height(i) / 2;
    if (interactive < 0 && ir >= 0 && interaction!.eventMask(ir, InteractionTable.eventsWord) != 0 && s.width(i) > 0 &&
        cy > 0 && cy < viewportHeight) {
      interactive = i;
    }
    for (final child in s.children(i)) {
      final ci = s.indexOf(child);
      if (ci > 0) {
        stack.add((ci, position));
      }
    }
  }
  return (live, texts, first, shownRight(laidOut), bottom, interactive);
}

/// Every text of the scene in tree order: a press that re-renders visibly changes it.
String _textDigest(SceneReader s) {
  final text = s.findTable(TextTable.key);
  final out = StringBuffer();
  void walk(int i) {
    final row = s.rowOf(text, i);
    if (row >= 0) {
      out
        ..write(s.str(text!, row, TextTable.text))
        ..write('\u0000');
    }
    for (final child in s.children(i)) {
      final ci = s.indexOf(child);
      if (ci > 0) {
        walk(ci);
      }
    }
  }

  if (s.isLive(rootNodeId)) {
    walk(rootNodeId);
  }
  return out.toString();
}

/// Visible press targets `(raw NodeId, center x, center y)`.
List<(int, double, double)> _pressTargets(SceneReader s, double viewportHeight) {
  final interaction = s.findTable(InteractionTable.key);
  return [
    for (var i = 1; i < s.nodeCapacity; i++)
      if (s.rowOf(interaction, i) case final r when r >= 0)
        if (interaction!.eventMask(r, InteractionTable.eventsWord) & NvInteractionEventSet.press != 0 &&
            s.width(i) > 0 &&
            s.y(i) + s.height(i) / 2 > 0 &&
            s.y(i) + s.height(i) / 2 < viewportHeight)
          (s.nodeId(i), s.x(i) + s.width(i) / 2, s.y(i) + s.height(i) / 2),
  ];
}

bool _sameBytes(Uint8List a, Uint8List b) {
  if (a.length != b.length) {
    return false;
  }
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) {
      return false;
    }
  }
  return true;
}

/// Slice 2B-0 embedding-host hooks against the kitchen sink.
void _runtimeHooks(Check c, RuntimeSession session) {
  // ---- resource_payload: every published resource word resolves inside the scene read -----
  c.throwsA<StateError>(() => session.resourcePayload(1), 'resource payload outside withScene');
  final resolved = session.withScene((s) {
    c.eq(session.resourcePayload(0), null, 'resource id 0 is absent');
    c.eq(session.resourcePayload(0xFFFFFF), null, 'unknown resource id is NOT_FOUND');
    var n = 0;
    for (final info in nvTables) {
      final table = s.findTable(info.key);
      if (table == null) {
        continue;
      }
      for (final field in info.fields.where((f) => f.kind == FieldKind.resource)) {
        final expectedKind = field.resourceKind;
        c.that(expectedKind != null, '${info.name} word ${field.word} has generated resourceKind');
        for (var row = 0; row < table.rowCount; row++) {
          final id = table.resource(row, field);
          if (id == 0) {
            continue;
          }
          final got = session.resourcePayload(id);
          final again = session.resourcePayload(id);
          if (got == null || again == null) {
            c.that(false, '${info.name} resource $id resolves');
            continue;
          }
          c.eq(got.$1, expectedKind, '${info.name} word ${field.word} resource $id kind');
          c.that(got.$2.isNotEmpty, '${info.name} resource $id payload is non-empty');
          c.that(_sameBytes(again.$2, got.$2), '${info.name} resource $id payload is stable within one read');
          n++;
        }
      }
    }
    return n;
  });
  c.that(resolved > 0, 'kitchen sink publishes resources ($resolved resolved)');

  // ---- set_props / drain_emitted_events / snapshot / hot patch ------------------------------
  c.eq(session.setProps(const {}), false, 'empty props change nothing');
  c.eq(session.setProps({'unknown': 1, 'nested': {'a': [1, 'b']}}), false, 'unknown props change nothing');
  c.eq(session.drainEmittedEvents(), const <RuntimeEvent>[], 'kitchen sink emits no events');
  final snapshot = session.snapshotState();
  c.that(snapshot.isNotEmpty, 'snapshot carries app state (${snapshot.length} bytes)');
  session.restoreState(snapshot);
  session.tick(0);
  c.that(_sameBytes(session.snapshotState(), snapshot), 'restore -> snapshot round-trips');
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => session.applyHotPatch(Uint8List(4)), 'malformed NV_HOT_PATCH patch');

  // ---- state files (crash-atomic StateFile round trip) --------------------------------------
  final dir = Directory.systemTemp.createTempSync('nv_state_');
  try {
    final path = '${dir.path}/app.nv';
    c.eq(session.restoreStateFile(path, 1), false, 'missing state file restores nothing');
    c.eq(session.saveStateFile(path, 1), true, 'kitchen sink state saved');
    c.that(File(path).existsSync(), 'state file written');
    c.eq(session.restoreStateFile(path, 1), true, 'state file restores');
    session.tick(0);
    c.that(_sameBytes(session.snapshotState(), snapshot), 'file restore -> snapshot round-trips');
    session.clearStateFile(path);
    session.clearStateFile(path);
    c.that(!File(path).existsSync(), 'clear deletes the file (idempotent)');
  } finally {
    dir.deleteSync(recursive: true);
  }
}

/// Encodes a minimal valid core-only `NV02` keyframe creating [childCount] children under
/// `rootNodeId` (zero optional module tables) so `saveFrame0File` -> `bootFrame0File` round-trips
/// against `core_tables_schema_hash()`.
Uint8List _coreOnlyFrame0Nv02({required int childCount}) {
  final totalNodes = 1 + childCount;
  final words = <int>[
    0x3230564E, // "NV02" LE
    3, // version = 3, flags = 0
    1, 0, // frame = 1 (u64 LE)
    2, // op_count = 2 (CreateNodes, SetChildren)
    0, // total_words placeholder
    3 | (totalNodes << 16), // Op::CreateNodes (3), table 0, count = root + children
    totalNodes, // payload_words
    rootNodeId,
    for (var i = 0; i < childCount; i++) rootNodeId + 1 + i,
    9 | (1 << 16), // Op::SetChildren (9), table 0, count = 1
    2 + childCount, // payload_words = parent + n + children
    rootNodeId,
    childCount,
    for (var i = 0; i < childCount; i++) rootNodeId + 1 + i,
  ];
  words[5] = words.length;
  final out = Uint8List(words.length * 4);
  final bd = ByteData.sublistView(out);
  for (var i = 0; i < words.length; i++) {
    bd.setUint32(i * 4, words[i], Endian.little);
  }
  return out;
}

/// Runtime ABI v6 wrapper invocation against live `libnv_runtime`: `measureSurface`,
/// `setIntrinsicSizeInvalidatedListener`, `saveFrame0File` / `bootFrame0File` / `bootFrame0Bytes`,
/// `setHostCallbacks`, `completeHostRequest`, `pushHostEvent`, and `publishHostChannel`.
void _v6MeasureFrame0AndHostServices(Check c, RuntimeApi api, RuntimeSession attached) {
  // 1. `measureSurface` DRY_RUN + IDEAL + invalid constraints against live kitchen-sink scene.
  final bounded = attached.measureSurface(minW: 0, minH: 0, maxW: 320, maxH: 240, flags: nvMeasureFlagDryRun);
  c.that(bounded.width > 0 && bounded.width <= 320.5 && bounded.height > 0 && bounded.height <= 240.5,
      'bounded measureSurface fits [0..320] x [0..240] (${bounded.width}x${bounded.height})');
  final ideal = attached.measureSurface(
      minW: 0, minH: 0, maxW: 100, maxH: 50, flags: nvMeasureFlagDryRun | nvMeasureFlagIdeal);
  c.that(ideal.width > 0 && ideal.height > 0, 'ideal measureSurface returns positive size');
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => attached.measureSurface(minW: -1), 'negative minW rejected');

  // 1b. `focusTraverse`: traverses live kitchen-sink focusables and rejects invalid direction.
  final firstFocus = attached.focusTraverse(0, nvFocusDirFirst);
  c.that(firstFocus.target != 0, 'focusTraverse(First) finds a focusable in kitchen sink');
  final nextFocus = attached.focusTraverse(firstFocus.target, nvFocusDirNext, flags: nvFocusTraverseNoWrap);
  c.that(nextFocus.target != firstFocus.target, 'focusTraverse(Next) advances from First');
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => attached.focusTraverse(0, 99), 'invalid focus direction rejected');

  // 1c. `dispatchEventsEx` & `dispatchEventBatchEx`: live runtime disposition + changed propagation.
  final emptyEx = attached.dispatchEventsEx(const []);
  c.eq(emptyEx.changed, false, 'dispatchEventsEx([]) reports unchanged');
  c.eq(emptyEx.disposition, nvInputDispositionPassThrough, 'dispatchEventsEx([]) reports PASS_THROUGH');
  final keyEx = attached.dispatchEventsEx([
    RuntimeEvent.key(NvInteractionEvent.keyDown, rootNodeId, 'a', 'KeyA', timestampUs: 1),
  ]);
  c.that(
      keyEx.disposition == nvInputDispositionPassThrough ||
          keyEx.disposition == nvInputDispositionConsumed ||
          keyEx.disposition == nvInputDispositionConsumedPreventDefault,
      'dispatchEventsEx returns a valid NV_INPUT_DISPOSITION_* code (${keyEx.disposition})');
  final focusBatch = EventBatch.encode(
    [RuntimeEvent.focus(firstFocus.target, timestampUs: 2)],
    defaultSurfaceId: attached.surfaceId,
  );
  final focusEx = attached.dispatchEventBatchEx(focusBatch);
  c.eq(focusEx.changed, true, 'dispatchEventBatchEx focus move marks scene changed');
  c.eq(focusEx.disposition, nvInputDispositionPassThrough, 'passive focus move reports PASS_THROUGH');

  // 1d. `tickEx`: verifies exact changed flag, steady-state Idle demand, and disposed rejection.
  final tickEx1 = attached.tickEx(0.016, 1000);
  c.eq(tickEx1.changed, true, 'tickEx publishes pending focus frame');
  c.eq(tickEx1.demand, nvTickDemandIdle, 'tickEx settles to IDLE on kitchen sink');
  c.eq(tickEx1.nextTickMs, 0, 'tickEx IDLE reports nextTickMs == 0');
  c.eq(tickEx1.flags, 0, 'tickEx reserved flags == 0');
  final tickEx2 = attached.tickEx(0.016, 1016);
  c.eq(tickEx2.changed, false, 'subsequent steady-state tickEx reports changed == false');
  c.eq(tickEx2.demand, nvTickDemandIdle, 'steady-state tickEx stays IDLE');
  c.eq(tickEx2.nextTickMs, 0, 'steady-state tickEx nextTickMs == 0');
  final ephemeral = RuntimeSession(api, width: 100, height: 100, scaleFactor: 1);
  ephemeral.dispose();
  var disposedThrew = false;
  try {
    ephemeral.tickEx(0.016, 1032);
  } on StateError {
    disposedThrew = true;
  }
  c.eq(disposedThrew, true, 'disposed RuntimeSession rejects tickEx with StateError');

  // 2. `setIntrinsicSizeInvalidatedListener`: register, re-register, and clear cleanly.
  attached.setIntrinsicSizeInvalidatedListener(() {});
  attached.setIntrinsicSizeInvalidatedListener(() {});
  attached.setIntrinsicSizeInvalidatedListener(null);

  // 3. Frame-0 save -> boot via file & bytes into fresh sessions.
  //    Kitchen sink uses optional module table `HtmlDataAttrs`, so its `frame0.nv02` carries a
  //    non-core schema hash (rejected by core-only cold boot); core-only scenes round-trip fully.
  final dir = Directory.systemTemp.createTempSync('nv_frame0_');
  try {
    final ksPath = '${dir.path}/kitchen_sink_frame0.nv02';
    c.eq(attached.saveFrame0File(ksPath, appBuildId: 77, envHash: 88), true, 'saveFrame0File persists kitchen sink');
    c.that(File(ksPath).existsSync(), 'kitchen-sink frame0.nv02 exists on disk');
    final ksBytes = File(ksPath).readAsBytesSync();
    c.that(ksBytes.length > 40, 'kitchen-sink frame0.nv02 non-empty');

    final corePath = '${dir.path}/core_frame0.nv02';
    final coreProducer = RuntimeSession(api, width: 390, height: 844, scaleFactor: 3);
    try {
      coreProducer.submitNv02(_coreOnlyFrame0Nv02(childCount: 12));
      coreProducer.tick(0);
      c.eq(coreProducer.saveFrame0File(corePath, appBuildId: 77, envHash: 88), true,
          'saveFrame0File persists core-only scene');
    } finally {
      coreProducer.dispose();
    }
    c.that(File(corePath).existsSync(), 'core frame0.nv02 exists on disk');
    final savedBytes = File(corePath).readAsBytesSync();
    c.that(savedBytes.length > 40, 'core frame0.nv02 non-empty');

    final cold = RuntimeSession(api, width: 390, height: 844, scaleFactor: 3);
    try {
      c.eq(cold.saveFrame0File('${dir.path}/empty.nv02', appBuildId: 77, envHash: 88), false, 'empty surface saveFrame0File returns false');
      c.eq(cold.bootFrame0File('${dir.path}/missing.nv02', appBuildId: 77, envHash: 88), false,
          'missing frame0 file returns false');
      c.eq(cold.bootFrame0Bytes(ksBytes, appBuildId: 77, envHash: 88), false,
          'core-only bootFrame0Bytes rejects optional-module-table snapshot');
      c.eq(cold.bootFrame0File(corePath, appBuildId: 77, envHash: 88), true, 'bootFrame0File succeeds');
      final bootedNodes = cold.withScene((s) => _summarize(s, viewportHeight: 844).$1);
      c.eq(bootedNodes, 13, 'bootFrame0File published live tree ($bootedNodes nodes)');
      c.eq(cold.bootFrame0Bytes(savedBytes, appBuildId: 77, envHash: 88), true, 'bootFrame0Bytes succeeds');
      c.eq(cold.bootFrame0Bytes(Uint8List.fromList([1, 2, 3, 4]), appBuildId: 77, envHash: 88), false,
          'corrupt bootFrame0Bytes returns false');
      c.eq(cold.bootFrame0File(corePath, appBuildId: 78, envHash: 88), false, 'mismatched buildId returns false');
      c.that(!File(corePath).existsSync(), 'mismatched NV02 frame0 file auto-removed');
    } finally {
      cold.dispose();
    }
  } finally {
    dir.deleteSync(recursive: true);
  }

  // 4. Host callbacks & cross-thread ingress wrappers (both empty and non-empty payloads).
  attached.setHostCallbacks(ffi.nullptr);
  attached.completeHostRequest(999, 0);
  attached.completeHostRequest(999, 0, Uint8List.fromList([1, 2, 3]));
  attached.pushHostEvent(0x1001, 5);
  attached.pushHostEvent(0x1001, 5, Uint8List.fromList([4, 5]));
  attached.pushHostEnvironment(nvHostToolkitFlutter, const <Key64>[]);
  attached.pushHostEnvironment(nvHostToolkitFlutter, <Key64>[TextTable.key, VisualTable.key]);
  attached.publishHostChannel(12);
  attached.publishHostChannel(12, flags: 1, payload: Uint8List.fromList([6, 7]));
  c.that(api.directEventSink.emitFn != ffi.nullptr, 'api.directEventSink exposes non-null emitFn');
  c.that(api.directAsyncDonePtr != ffi.nullptr, 'api.directAsyncDonePtr exposes non-null fn');
  c.that(attached.directEventSink.emitFn == api.directEventSink.emitFn, 'session.directEventSink matches api');
  final tok = attached.directSurfaceTokenStruct();
  final (tokSid, tokGen) = attached.directSurfaceToken();
  c.eq((tok.surfaceId, tok.reloadGen), (tokSid, tokGen), 'directSurfaceTokenStruct matches directSurfaceToken');
  final canonBroadcast = nvSurfaceToken(surfaceId: 0, reloadGen: 99);
  c.eq((canonBroadcast.surfaceId, canonBroadcast.reloadGen), (0, 0), 'nvSurfaceToken canonicalizes broadcast');
  attached.directAsyncDone(999999, ModStatus.cancelled.code);
  attached.directAsyncDone(999998, ModStatus.ok.code, Uint8List.fromList([1, 2, 3, 4]));
  c.eq(
    attached.directEventEmit(0, 0, 0x14, 1, payload: Uint8List.fromList([7, 8, 9])),
    ModStatus.ok.code,
    'directEventEmit handles non-empty payload via HybridArena cleanly',
  );
  c.eq(
    attached.directEventEmit(0, 0, 0x14, 1),
    ModStatus.ok.code,
    'directEventEmit handles empty payload without allocation cleanly',
  );
  c.eq(
    directEmitEventBytes(api.directEventSink, canonBroadcast, 0x14, 1, false, Uint8List(0)),
    ModStatus.ok.code,
    'directEmitEventBytes handles empty payload cleanly',
  );
}

/// Real app-emitted events across the runtime C ABI: `libnativeview_host_fixture_app` echoes props as a
/// structured `Custom` event (`NvBinValue` payload) and, on `malformed`, first emits a `"malformed"`
/// custom event carrying invalid `NvBinValue` payload bytes (`[0xFF]`).
void _fixtureAppEvents(Check c, RuntimeApi api) {
  final session = RuntimeSession(api, surfaceId: 7);
  try {
    session.attachAppLibrary(ffi.DynamicLibrary.open(_lib('NV_HOST_FIXTURE_APP_LIB', 'nativeview_host_fixture_app')));
    session.tick(0);
    c.eq(session.drainEmittedEvents(), const <RuntimeEvent>[], 'nothing emitted before props');
    c.eq(session.setProps({'count': 3, 'label': 'hi'}), true, 'new props re-render the fixture app');
    final events = session.drainEmittedEvents();
    c.eq(events.length, 1, 'one emitted event');
    if (events case [final e]) {
      c.eq(e.table, nvTableCustom, 'custom table');
      c.that(e.isCustom, 'custom event');
      c.eq((e.name, e.nodeId, e.surfaceId), ('props', 1, 7), 'name + node + surface');
      c.eq(jsonEncode(e.value), '{"count":2,"keys":["count","label"],"ok":true,"ratio":0.5}', 'structured value');
    }
    c.eq(session.drainEmittedEvents(), const <RuntimeEvent>[], 'draining is destructive');
    c.eq(session.setProps({'count': 3, 'label': 'hi'}), false, 'identical props change nothing');
    c.eq(session.setProps({'malformed': true}), true, 'malformed request re-renders');
    final mixed = session.drainEmittedEvents();
    c.eq(mixed.map((e) => e.name).join('|'), 'malformed|props', 'malformed payload leaves batch intact');
    if (mixed.length == 2) {
      c.eq(mixed[0].value, null, 'invalid NvBinValue decodes as null value');
      c.eq(mixed[0].data?.toList().join(','), '255', 'invalid NvBinValue raw bytes preserved');
      c.eq(jsonEncode(mixed[1].value), '{"count":1,"keys":["malformed"],"ok":true,"ratio":0.5}', 'second event intact');
    }
    // Wake listener swaps: re-registering and clearing never leaves a dangling callable.
    session.setWakeListener(() {});
    session.setWakeListener(() {});
    session.setWakeListener(null);
  } finally {
    session.dispose();
  }
}

Future<void> main() async {
  final c = Check();
  runRuntimeIngress(c);
  c.throwsA<ArgumentError>(() => RuntimeApi.open('/nonexistent/libnv_runtime_missing.dylib'), 'missing library');
  final runtimeLibPath = _lib('NV_RUNTIME_LIB', 'nv_runtime');
  final api = RuntimeApi.open(runtimeLibPath);
  c.eq(api.lastError(), '', 'no error before any call');

  final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 3);
  c.that(!session.isDisposed, 'created');
  session.tick(1 / 60); // publishes the initial empty frame
  c.eq(session.tick(1 / 60), false, 'idle tick publishes nothing');
  session.withScene((s) {
    c.eq(s.childCount(rootNodeId), 0, 'empty scene root has no children');
  });
  c.throwsA<StateError>(() => session.withScene((_) => session.withScene((_) {})), 'withScene is not re-entrant');
  c.throwsA<StateError>(() => session.withScene((_) => session.dispose()), 'dispose inside withScene');
  c.that(!session.isDisposed, 'rejected dispose leaves the session live');
  c.eq(session.withScene((s) => s.nodeCapacity) >= 0, true, 'scene still readable after the rejected dispose');
  final first = session.withScene((s) => s);
  c.that(identical(session.withScene((s) => s), first), 'unchanged publication reuses the validated reader');
  session.withScene((_) => _expectStatus(c, NvRuntimeStatus.busy, () => session.tick(0), 'tick while scene held'));
  session.submitNv02(Uint8List(0));
  _expectStatus(c, NvRuntimeStatus.io, () => session.submitNv02(Uint8List.fromList([1, 2, 3, 4, 5, 6, 7, 8])),
      'garbage NV02 frame is a wire decode error');
  _expectStatus(c, NvRuntimeStatus.notFound, () => session.scrollBy(rootNodeId, 0, 10), 'root is no scroll container');
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => session.scrollBy(rootNodeId, double.nan, 0), 'non-finite scroll');
  _expectStatus(c, NvRuntimeStatus.notFound, () => session.scrollTo(rootNodeId, 0, 10), 'root goes nowhere');
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => session.scrollTo(rootNodeId, 0, double.infinity), 'non-finite place');
  c.eq(session.hitTest(10, 10), null, 'empty scene hit-test misses');
  c.throwsA<Object>(() => session.dispatchEvents([RuntimeEvent.tableText(Key64.of('nv.test.sample'), 0, '\uD800', nodeId: 1)]), 'lone surrogate rejected');
  c.eq(session.dispatchEvents(const []), false, 'empty batch');
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => session.pairConnect('not a uri'), 'malformed pair uri');
  c.eq(session.isPairConnected, false, 'not paired');

  // ---- live app: kitchen-sink module attached through `nv_get_interface` -------------------
  final kitchenSinkPath = _lib('NV_KITCHEN_SINK_LIB', 'nativeview_example_kitchen_sink');
  final module = ffi.DynamicLibrary.open(kitchenSinkPath);
  var wakes = 0;
  session
    ..setWakeListener(() => wakes++)
    ..attachAppLibrary(module);
  c.that(identical(session.appLibrary, module), 'module kept alive');
  c.eq(session.tick(1 / 60), true, 'first tick publishes the app frame');
  final (live, texts, firstText, right, bottom, interactive) = session.withScene((s) {
    c.that(s.dirtyIndices.isNotEmpty, 'first frame marks nodes dirty');
    c.that(s.findTable(VisualTable.key) != null, 'visual table published');
    final visual = s.findTable(VisualTable.key)!;
    c.eq(visual.words, VisualTable.words, 'published visual layout matches generated words');
    final typo = s.findTable(TypographyTable.key);
    c.that(typo == null || typo.words == TypographyTable.words, 'typography words match');
    return _summarize(s, viewportHeight: 844);
  });
  c.that(live > 10, 'kitchen sink has a real tree ($live live nodes)');
  c.that(texts > 0 && firstText.isNotEmpty, 'text nodes decode ($texts, "$firstText")');
  c.that(right <= 390.5 && right > 100, 'layout fits the 390pt viewport ($right)');
  c.that(bottom > 0, 'layout has height ($bottom)');
  final m = session.metrics();
  c.that(m.liveNodes >= live && m.frameId > 0, 'metrics (${m.liveNodes} live, frame ${m.frameId})');
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => session.submitNv02(Uint8List.fromList([0, 0, 0, 0])),
      'NV02 rejected while an app is attached');

  if (interactive > 0) {
    final (cx, cy, id) = session.withScene((s) => (s.x(interactive) + s.width(interactive) / 2,
        s.y(interactive) + s.height(interactive) / 2, s.nodeId(interactive)));
    final hit = session.hitTest(cx, cy);
    c.eq(hit, id, 'runtime hit-test resolves the press target');
    // A press reaches the app: some visible press target re-renders and changes the scene's text.
    final before = session.withScene(_textDigest);
    final targets = session.withScene((s) => _pressTargets(s, 844));
    var rerendered = false, changed = false;
    for (final (target, x, y) in targets.take(40)) {
      rerendered = session.dispatchEvents([
            RuntimeEvent.pointer(NvInteractionEvent.pointerDown, target, x, y),
            RuntimeEvent.pointer(NvInteractionEvent.pointerUp, target, x, y),
            RuntimeEvent.press(target, x, y),
          ]) ||
          rerendered;
      session.tick(1 / 60);
      if (session.withScene(_textDigest) != before) {
        changed = true;
        break;
      }
    }
    c.that(rerendered, 'a press requests a re-render (${targets.length} targets)');
    c.that(changed, 'a press changes the published scene text');
    // Structured values cross the ABI (status ok); their app-side round-trip is asserted once
    // `drain_emitted_events` (Slice 2B-0) exposes app-emitted events.
    session.dispatchEvents([
      RuntimeEvent.custom(rootNodeId, 'command', value: {
        'n': 1,
        'list': [1.5, 'x', null, true],
        'bin': DynamicValue.fromObject({'deep': [1]}),
      }),
    ]);
    c.throwsA<ArgumentError>(
        () => session.dispatchEvents([const RuntimeEvent.custom(rootNodeId, 'bad', value: Object())]), 'unsupported value');
    session.tick(1 / 60);
  } else {
    c.that(false, 'kitchen sink exposes an interactive node');
  }

  // Host scroll is published on the next tick as the container's visual child shift.
  final scroller = session.withScene((s) {
    final t = s.findTable(ScrollTable.key);
    for (var i = 1; t != null && i < s.nodeCapacity; i++) {
      if (s.rowOf(t, i) >= 0) {
        return s.nodeId(i);
      }
    }
    return 0;
  });
  if (scroller != 0) {
    final (sx, sy) = session.scrollBy(scroller, 0, 120);
    c.that(sy > 0 && sx == 0, 'kitchen sink scroll container scrolls ($sy)');
    c.eq(session.withScene((s) => s.scrollShift(s.indexOf(scroller))), (0.0, 0.0), 'not published before tick');
    c.eq(session.tick(0), true, 'scroll republishes');
    c.eq(session.withScene((s) => s.scrollShift(s.indexOf(scroller))), (sx, sy), 'published shift = scroll offset');
    c.eq(session.scrollTo(scroller, sx, sy), (sx, sy), 'it is there already');
    c.eq(session.tick(0), false, 'which is no news');
    c.eq(session.scrollTo(scroller, 0, sy / 2), (0.0, sy / 2), 'a place, not a distance');
    c.eq(session.scrollTo(scroller, 0, 1e6).$2 >= sy, true, 'as far as the content goes');
    c.eq(session.scrollTo(scroller, 0, -1e6), (0.0, 0.0), 'not before the start');
    session.tick(0);
    c.eq(session.withScene((s) => s.scrollShift(s.indexOf(scroller))), (0.0, 0.0), 'scrolled back: zero shift');
  } else {
    c.that(false, 'kitchen sink exposes a scroll container');
  }

  _runtimeHooks(c, session);
  _v6MeasureFrame0AndHostServices(c, api, session);
  _fixtureAppEvents(c, api);
  runLeafMeasureFfi(c, api, kitchenSinkPath);
  runParagraphMeasureFfi(c, api, kitchenSinkPath);
  runBoxShapeFfi(c, api, session);

  session.setViewport(800, 600, 1);
  session.tick(1 / 60);
  final wide = session.withScene((s) => _summarize(s).$4);
  c.that(wide > right, 'wider viewport relayouts natively ($right -> $wide)');
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => session.setViewport(-1, 600, 1), 'negative viewport');

  // Memory pressure notification across C ABI + invalid level rejection.
  for (final level in NvMemoryPressureLevel.values) {
    final report = session.notifyMemoryPressure(level);
    c.that(report.participantsNotified >= 0 && report.bytesFreed >= 0 && report.entriesEvicted >= 0,
        'notifyMemoryPressure(${level.name}) succeeds');
  }
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => session.notifyMemoryPressureCode(0), 'pressure level 0');
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => session.notifyMemoryPressureCode(4), 'pressure level 4');
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => session.notifyMemoryPressureCode(257), 'pressure level 257');
  _expectStatus(c, NvRuntimeStatus.invalidArg, () => session.notifyMemoryPressureCode(-1), 'pressure level -1');

  session.detachApp();
  c.eq(session.appLibrary, null, 'detach drops the module');
  session.setWakeListener(null);
  session.dispose();
  session.dispose();
  c.that(session.isDisposed, 'disposed');
  c.throwsA<StateError>(() => session.tick(0), 'use after dispose');
  c.throwsA<StateError>(
      () => session.notifyMemoryPressure(NvMemoryPressureLevel.critical), 'notifyMemoryPressure after dispose');
  c.throwsA<StateError>(
      () => session.directEventEmit(0, 0, 1, 1, payload: Uint8List.fromList([1, 2, 3])),
      'directEventEmit after dispose');
  c.throwsA<StateError>(() => session.directSurfaceToken(), 'directSurfaceToken after dispose');
  // The kitchen sink has no async work and nothing is paired here, so the runtime never wakes this
  // session: `wakes` stays 0. Wake delivery from pair frames is asserted natively
  // (`packages/core/runtime/tests/pair_integration.rs`).
  c.eq(wakes, 0, 'no spurious wakes from a synchronous app');

  await runRouterTransportFfi(c, api, runtimeLibPath);

  c.finish('nativeview_host runtime ffi');
}
