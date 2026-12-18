//! Real Dart (`dart analyze --fatal-infos` + live Dart VM loading compiled Rust cdylib) runtime
//! test exercising EXT-2, EXT-3, EXT-4, and EXT-5.

use crate::common;
use crate::common::rustc::Rustc;
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

use super::{NATIVE_RUST_PROVIDER_SRC, PHASE5_EXT_SPEC, temp_test_dir};

const DART_DRIVER_SRC: &str = r#"
import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'package:nv_phase5_dart/phase5_ext_hybrid.generated.dart';

typedef _DoneCb = ffi.Void Function(
  ffi.Pointer<ffi.Void>,
  ffi.Uint64,
  ffi.Int32,
  ffi.Pointer<ffi.Uint8>,
  ffi.Size,
);
typedef _EventSinkCb = ffi.Int32 Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Uint32,
  ffi.Uint32,
  ffi.Uint32,
  ffi.Pointer<ffi.Uint8>,
  ffi.Size,
);
typedef _WireSyncNative = ffi.Int32 Function(
  ffi.Uint32,
  ffi.Pointer<ffi.Uint8>,
  ffi.Size,
  ffi.Pointer<ffi.NativeFunction<_DoneCb>>,
  ffi.Pointer<ffi.Void>,
);
typedef _WireSyncDart = int Function(
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.NativeFunction<_DoneCb>>,
  ffi.Pointer<ffi.Void>,
);
typedef _WireAsyncNative = ffi.Int32 Function(
  ffi.Uint64,
  ffi.Uint32,
  ffi.Pointer<ffi.Uint8>,
  ffi.Size,
  ffi.Pointer<ffi.NativeFunction<_DoneCb>>,
  ffi.Pointer<ffi.Void>,
);
typedef _WireAsyncDart = int Function(
  int,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.NativeFunction<_DoneCb>>,
  ffi.Pointer<ffi.Void>,
);
typedef _SetEventSinkNative = ffi.Void Function(
  ffi.Pointer<ffi.NativeFunction<_EventSinkCb>>,
  ffi.Pointer<ffi.Void>,
);
typedef _SetEventSinkDart = void Function(
  ffi.Pointer<ffi.NativeFunction<_EventSinkCb>>,
  ffi.Pointer<ffi.Void>,
);

typedef _FreeBufNative = ffi.Void Function(ffi.Pointer<ffi.Uint8>, ffi.Size);
typedef _FreeBufDart = void Function(ffi.Pointer<ffi.Uint8>, int);

final class _LiveRustWireTransport implements NvServiceTransport {
  _LiveRustWireTransport(ffi.DynamicLibrary lib)
      : _wireSync = lib.lookupFunction<_WireSyncNative, _WireSyncDart>('nv_test_phase5_wire_sync'),
        _wireAsync = lib.lookupFunction<_WireAsyncNative, _WireAsyncDart>('nv_test_phase5_wire_async_owned'),
        _freeBuf = lib.lookupFunction<_FreeBufNative, _FreeBufDart>('nv_test_phase5_free_buf'),
        _setEventSink =
            lib.lookupFunction<_SetEventSinkNative, _SetEventSinkDart>('nv_test_phase5_set_event_sink') {
    _eventCallable = ffi.NativeCallable<_EventSinkCb>.isolateLocal(_onRustEvent, exceptionalReturn: 0);
    _setEventSink(_eventCallable.nativeFunction, ffi.nullptr);
  }

  final _WireSyncDart _wireSync;
  final _WireAsyncDart _wireAsync;
  final _FreeBufDart _freeBuf;
  final _SetEventSinkDart _setEventSink;
  late final ffi.NativeCallable<_EventSinkCb> _eventCallable;
  final StreamController<NvRawHostEvent> _eventCtrl = StreamController<NvRawHostEvent>.broadcast();
  int _nextReq = 1;

  int _onRustEvent(
    ffi.Pointer<ffi.Void> ctx,
    NvSurfaceToken surface,
    int serviceId,
    int eventId,
    int flags,
    ffi.Pointer<ffi.Uint8> ptr,
    int len,
  ) {
    if (serviceId != Phase5ExtDirectConstants.serviceId) return 0;
    final payload = (ptr != ffi.nullptr && len > 0)
        ? Uint8List.fromList(ptr.asTypedList(len))
        : Uint8List(0);
    _eventCtrl.add(
      NvRawHostEvent(serviceId: serviceId, eventId: eventId, flags: flags, payload: payload),
    );
    return 0;
  }

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != Phase5ExtDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    var status = ModStatus.ok.code;
    var reply = Uint8List(0);
    final cb = ffi.NativeCallable<_DoneCb>.isolateLocal(
      (ffi.Pointer<ffi.Void> ctx, int reqId, int st, ffi.Pointer<ffi.Uint8> p, int n) {
        status = st;
        if (p != ffi.nullptr && n > 0) {
          reply = Uint8List.fromList(p.asTypedList(n));
        }
      },
    );
    final reqPtr = request.isEmpty ? ffi.nullptr : NativeHeap.zeroed<ffi.Uint8>(request.length);
    try {
      if (request.isNotEmpty) {
        reqPtr.asTypedList(request.length).setAll(0, request);
      }
      _wireSync(methodId, reqPtr, request.length, cb.nativeFunction, ffi.nullptr);
    } finally {
      if (request.isNotEmpty) NativeHeap.free(reqPtr);
      cb.close();
    }
    if (status != ModStatus.ok.code) {
      throw DirectException(status, 'rust wire error');
    }
    return reply;
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) {
    final reqId = _nextReq++;
    final completer = Completer<Uint8List>();
    late final ffi.NativeCallable<_DoneCb> cb;
    cb = ffi.NativeCallable<_DoneCb>.listener(
      (ffi.Pointer<ffi.Void> ctx, int id, int st, ffi.Pointer<ffi.Uint8> p, int n) {
        final payload = (p != ffi.nullptr && n > 0)
            ? Uint8List.fromList(p.asTypedList(n))
            : Uint8List(0);
        if (p != ffi.nullptr && n > 0) {
          _freeBuf(p, n);
        }
        cb.close();
        if (!completer.isCompleted) {
          if (st != ModStatus.ok.code) {
            completer.completeError(DirectException(st, 'rust async err'));
          } else {
            completer.complete(payload);
          }
        }
      },
    );
    final reqPtr = request.isEmpty ? ffi.nullptr : NativeHeap.zeroed<ffi.Uint8>(request.length);
    try {
      if (request.isNotEmpty) {
        reqPtr.asTypedList(request.length).setAll(0, request);
      }
      _wireAsync(reqId, methodId, reqPtr, request.length, cb.nativeFunction, ffi.nullptr);
    } finally {
      if (request.isNotEmpty) NativeHeap.free(reqPtr);
    }
    return completer.future;
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) => _eventCtrl.stream;

  void dispose() {
    _setEventSink(ffi.nullptr, ffi.nullptr);
    _eventCallable.close();
    _eventCtrl.close();
  }
}

void _check(bool cond, String msg) {
  if (!cond) {
    stderr.writeln('FAIL: $msg');
    exit(1);
  }
}

Future<void> main(List<String> args) async {
  final lib = ffi.DynamicLibrary.open(args[0]);
  final tx = _LiveRustWireTransport(lib);
  final client = Phase5ExtClient.transport(tx);

  try {
    // 1. EXT-5: Nested + recursive sealed class (all 5 variants).
    const root = AstNodeParagraph(
      id: 7,
      children: <AstNode>[
        AstNodeEmpty(),
        AstNodeText('dart-hello'),
        AstNodeSpan(10, 20),
        AstNodeLink(
          href: 'https://nativeview.org',
          body: AstNodeLink(href: 'inner', body: AstNodeText('leaf')),
        ),
      ],
    );

    // 2. EXT-3: Subscribe to push event streams.
    final updFuture = client.docUpdated.first;
    final statusFuture = client.lastStatus.first;

    // 3. EXT-4 + EXT-5 + EXT-3 + EXT-2 full lifecycle.
    final doc = client.openDoc('dart-doc', root);
    _check(client.liveHandleCount() == 1, '1 live handle');
    final readBack = client.readDoc(doc);
    _check(readBack == root, 'recursive AstNode round-trip');

    const nextAst = AstNodeSpan(3, 9);
    _check(client.updateDoc(doc, nextAst) == 2, 'revision 2');

    final updEv = await updFuture;
    _check(updEv.revision == 2 && updEv.node == nextAst, 'EXT-3 onDocUpdated Stream received');
    final statusEv = await statusFuture;
    _check(statusEv.status == 'doc:1:rev:2', 'EXT-3 retained onLastStatus Stream received');

    // EXT-2: Future async summarizeAsync via generated dispatch_phase5_ext_wire_async.
    final summary = await client.summarizeAsync(doc, 5);
    _check(summary == 'dart-doc:r2:span(3,9)', 'EXT-2 async summarize matched: $summary');

    // EXT-4: explicit close -> double-close + use-after-close throw NullHandle.
    doc.close();
    _check(client.liveHandleCount() == 0, '0 handles after close');

    var doubleClosed = false;
    try {
      doc.close();
    } on DirectException catch (e) {
      doubleClosed = e.statusCode == ModStatus.nullHandle.code;
    }
    _check(doubleClosed, 'double close rejected with NullHandle');

    var useAfterClosed = false;
    try {
      client.readDoc(doc);
    } on DirectException catch (e) {
      useAfterClosed = e.statusCode == ModStatus.nullHandle.code;
    }
    _check(useAfterClosed, 'use-after-close rejected with NullHandle');

    // EXT-4: explicit client.closeDoc(h) + double close.
    final doc2 = client.openDoc('explicit', const AstNodeEmpty());
    client.closeDoc(doc2);
    var doubleClientClose = false;
    try {
      client.closeDoc(doc2);
    } on DirectException catch (e) {
      doubleClientClose = e.statusCode == ModStatus.nullHandle.code;
    }
    _check(doubleClientClose, 'double client.closeDoc rejected');

    // 4. Malformed-wire rejection (unknown tag, truncated, trailing bytes, depth > 64).
    void expectMalformed(String name, void Function() fn) {
      var threw = false;
      try {
        fn();
      } catch (_) {
        threw = true;
      }
      _check(threw, 'malformed wire not rejected: $name');
    }

    expectMalformed('unknown tag', () => AstNode.decodeWire(WireReader(Uint8List.fromList(<int>[0xFF]))));
    expectMalformed('truncated Text', () => AstNode.decodeWire(WireReader(Uint8List.fromList(<int>[1]))));
    expectMalformed('trailing bytes', () {
      final r = WireReader(Uint8List.fromList(<int>[0, 0xAA]));
      AstNode.decodeWire(r);
      r.requireEnd();
    });
    expectMalformed('depth > 64', () {
      final w = WireWriter();
      for (var i = 0; i < 80; i++) {
        w.putU8(4);
        w.putStr('x');
      }
      w.putU8(0);
      AstNode.decodeWire(WireReader(w.toBytes()));
    });

    stdout.writeln('PHASE5_EXT_DART_OK');
  } finally {
    tx.dispose();
  }
}
"#;

#[test]
fn dart_ext2_ext3_ext4_ext5_real_runtime() {
    if !common::require_tool("dart") {
        return;
    }
    let dir = temp_test_dir("dart");
    let spec = parse_hybrid_rust_spec(PHASE5_EXT_SPEC).expect("parse phase5_ext");
    let out = generate_hybrid_target(&spec, HybridTarget::Dart).expect("generate Dart");

    let pkg_dir = dir.join("pkg");
    let lib_dir = pkg_dir.join("lib");
    let bin_dir = pkg_dir.join("bin");
    std::fs::create_dir_all(&lib_dir).unwrap();
    std::fs::create_dir_all(&bin_dir).unwrap();
    out.write_to_dir(&lib_dir).expect("write Dart generated");
    std::fs::write(bin_dir.join("main.dart"), DART_DRIVER_SRC).expect("write main.dart");

    common::dart::setup_offline_dart_pkg(&pkg_dir, "nv_phase5_dart");
    common::dart::analyze(&pkg_dir);

    let rustc = Rustc::locate();
    let rlib = rustc.build_hybrid_spec_lib(&dir, "phase5_ext", PHASE5_EXT_SPEC);
    let provider_rs = dir.join("provider.rs");
    std::fs::write(&provider_rs, NATIVE_RUST_PROVIDER_SRC).expect("write provider");
    let cdylib = dir.join(format!(
        "{}nv_phase5_ext_dart.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    ));
    rustc.build(
        &dir,
        &["--crate-type=cdylib"],
        &[("phase5_ext", rlib.as_path())],
        &provider_rs,
        &cdylib,
    );

    let stdout = common::dart::run(&pkg_dir, &bin_dir.join("main.dart"), &[cdylib.as_path()]);
    assert!(
        stdout.contains("PHASE5_EXT_DART_OK"),
        "Dart phase5_ext failed:\nstdout:\n{stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
