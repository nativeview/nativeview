import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_camera_flutter/nativeview_camera_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

final class _TestPaintingContext extends PaintingContext {
  _TestPaintingContext(super.containerLayer, super.estimatedBounds);

  void finish() => stopRecordingIfNeeded();
}

List<Layer> _flattenLayers(Layer root) {
  final out = <Layer>[];
  void walk(Layer layer) {
    out.add(layer);
    if (layer is ContainerLayer) {
      var c = layer.firstChild;
      while (c != null) {
        walk(c);
        c = c.nextSibling;
      }
    }
  }

  walk(root);
  return out;
}

SceneReader _buildCameraScene({
  required int sessionId,
  required int fit,
  required int mirror,
  double borderRadius = 16.0,
}) {
  const schema = Key64(0x1111, 0x2222);
  // Node capacity = 3: 0 (unused), 1 (root/camera), 2 (foreground HUD sibling/child)
  final rows = Uint32List(3 * nodeRowWords);
  // Node 1: live, table_set bit 0 (Visual) | bit 1 (CameraPreview), 1 child (node 2)
  rows[1 * nodeRowWords + 0] = 0x3;
  rows[1 * nodeRowWords + 5] = 0; // childOff
  rows[1 * nodeRowWords + 6] = 1; // childLen
  rows[1 * nodeRowWords + 7] = (0xFF << 8) | (1 << 24);
  // Node 2: live, table_set bit 0 (Visual), parent = 1
  rows[2 * nodeRowWords + 0] = 0x1;
  rows[2 * nodeRowWords + 4] = 1;
  rows[2 * nodeRowWords + 7] = (0xFF << 8) | (1 << 24);

  final rects = Float32List.fromList(<double>[
    0, 0, 0, 0, //
    10, 20, 200, 200, // node 1: camera preview
    10, 20, 60, 30, // node 2: HUD badge painted ABOVE camera texture
  ]);

  // Dense VisualTable (slot 0) for 3 nodes
  final visualWords = Uint32List(3 * VisualTable.words);
  for (var n = 0; n < 3; n++) {
    for (var w = 0; w < VisualTable.words; w++) {
      visualWords[n * VisualTable.words + w] = VisualTable.defaults[w];
    }
  }
  visualWords[1 * VisualTable.words + VisualTable.borderRadius.word] = f32ToBits(borderRadius);
  visualWords[2 * VisualTable.words + VisualTable.background.word] = 0xCCFFFFFF;
  final visualTable = TableReader(
    key: VisualTable.key,
    slot: 0,
    words: VisualTable.words,
    rowCount: 3,
    rows: ByteData.sublistView(visualWords),
  );

  // Sparse CameraPreviewTable (slot 1) attached to node 1
  final camWords = Uint32List.fromList(CameraPreviewTable.defaults);
  camWords[CameraPreviewTable.sessionId.word] = sessionId;
  camWords[CameraPreviewTable.fit.word] =
      (fit << CameraPreviewTable.fit.shift) | (mirror << CameraPreviewTable.mirror.shift);
  final camTable = TableReader.sparse(
    key: CameraPreviewTable.key,
    slot: 1,
    words: CameraPreviewTable.words,
    rows: ByteData.sublistView(camWords),
    owners: const <int>[1],
  );

  return SceneReader(
    expectedSchema: schema,
    schemaHash: schema,
    frameId: const Key64(1, 0),
    nodeCapacity: 3,
    rows: rows,
    rects: rects,
    textSlab: Uint8List(0),
    childrenSlab: Uint32List.fromList(<int>[2]),
    dirtyIndices: Uint32List(0),
    removedIds: Uint32List(0),
    facts: sceneFactEntries(
      topLayerStates: Uint8List(3),
      boxKinds: Uint8List(3),
      closeTarget: 0,
      topmostModal: 0,
    ),
    tables: <TableReader>[visualTable, camTable],
  );
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('CameraTextureLayerPainter computes cover, contain, fill rects and mirror policy accurately', () {
    const bounds = Rect.fromLTWH(0, 0, 200, 200);
    final contain = CameraTextureLayerPainter.computeDestRect(bounds, 1920, 1080, NvCameraResizeMode.contain);
    expect(contain.width, closeTo(200.0, 1e-4));
    expect(contain.height, closeTo(112.5, 1e-4));

    final cover = CameraTextureLayerPainter.computeDestRect(bounds, 1920, 1080, NvCameraResizeMode.cover);
    expect(cover.height, closeTo(200.0, 1e-4));
    expect(cover.width, closeTo(355.555, 1e-2));

    final fill = CameraTextureLayerPainter.computeDestRect(bounds, 1920, 1080, NvCameraResizeMode.fill);
    expect(fill, bounds);

    expect(CameraTextureLayerPainter.shouldMirror(NvCameraMirrorMode.always, false), isTrue);
    expect(CameraTextureLayerPainter.shouldMirror(NvCameraMirrorMode.never, true), isFalse);
    expect(CameraTextureLayerPainter.shouldMirror(NvCameraMirrorMode.auto, true), isTrue);
    expect(CameraTextureLayerPainter.shouldMirror(NvCameraMirrorMode.auto, false), isFalse);
    expect(CameraTextureLayerPainter.resolveRotationDeg(90, NvCameraOrientationLock.auto), 90);
    expect(CameraTextureLayerPainter.resolveRotationDeg(0, NvCameraOrientationLock.landscapeLeft), 90);
    expect(CameraTextureLayerPainter.resolveRotationDeg(0, NvCameraOrientationLock.landscapeRight), 270);
    expect(CameraTextureLayerPainter.resolveRotationDeg(0, NvCameraOrientationLock.portraitUpsideDown), 180);

    // Mirrored portrait (90 deg CW + horizontal mirror): scale(-1, 1) * rotate(90 deg) around center (100, 100).
    // (100 + 10, 100) -> rotated (100, 110) -> mirrored X stays (100, 110);
    // (100, 100 + 10) -> rotated (90, 100) -> mirrored X becomes (110, 100).
    final m90 = CameraTextureLayerPainter.buildTransformMatrix(bounds, 90, true);
    final pRight = MatrixUtils.transformPoint(m90, const Offset(110, 100));
    final pDown = MatrixUtils.transformPoint(m90, const Offset(100, 110));
    expect(pRight.dx, closeTo(100.0, 1e-6));
    expect(pRight.dy, closeTo(110.0, 1e-6));
    expect(pDown.dx, closeTo(110.0, 1e-6));
    expect(pDown.dy, closeTo(100.0, 1e-6));
  });

  test('CameraTextureLayerPainter paints TextureLayer in exact Z-order inside NvScenePainter', () {
    final registry = FlutterCameraTextureRegistry();
    var notifications = 0;
    registry.addListener(() => notifications++);
    registry.register(const CameraTextureEntry(
      sessionId: 7,
      textureId: 901,
      width: 1920,
      height: 1080,
      isMirrored: true,
    ));
    expect(notifications, 1);

    final layerPainter = CameraTextureLayerPainter(registry: registry);
    expect(layerPainter.repaint, same(registry));
    final scenePainter = NvScenePainter(layerPainters: <NvTableLayerPainter>[layerPainter]);
    expect(scenePainter.hasLayerPainters, isTrue);

    final scene = _buildCameraScene(
      sessionId: 7,
      fit: NvCameraResizeMode.contain,
      mirror: NvCameraMirrorMode.auto,
    );
    expect(CameraPreviewNode.readFromScene(scene, 1)?.sessionId, 7);

    final container = OffsetLayer();
    final pc = _TestPaintingContext(container, const Rect.fromLTWH(0, 0, 300, 300));
    scenePainter.paintWithContext(pc, NvSceneTree(scene), Offset.zero);
    pc.finish();

    final layers = _flattenLayers(container);
    final texIdx = layers.indexWhere((l) => l is TextureLayer && l.textureId == 901);
    expect(texIdx, greaterThan(0), reason: 'TextureLayer must be emitted inside ClipRRectLayer + TransformLayer');
    expect(layers.sublist(0, texIdx).any((l) => l is ClipRRectLayer), isTrue);
    expect(layers.sublist(0, texIdx).any((l) => l is TransformLayer), isTrue);
    // Child HUD badge (node 2) must paint into a PictureLayer strictly AFTER the TextureLayer!
    expect(layers.sublist(texIdx + 1).any((l) => l is PictureLayer), isTrue);

    final tex = layers[texIdx] as TextureLayer;
    expect(tex.rect.width, closeTo(200.0, 1e-3));
    expect(tex.rect.height, closeTo(112.5, 1e-3));

    registry.unregister(7);
    expect(registry.textureIdFor(7), isNull);
    expect(notifications, 2);
  });

  test('FlutterCameraChannelAdapter bridges MethodChannel L4 controls, textures, and surface teardown', () async {
    const channel = MethodChannel('io.github.nativeview.camera/flutter_test');
    final recordedCalls = <MethodCall>[];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async {
        recordedCalls.add(call);
        switch (call.method) {
          case 'refreshState':
            final capW = WireWriter();
            const CameraCapabilities(
              hasCamera: true,
              supportsPhoto: true,
              supportsVideoRecording: true,
              supportsTorch: true,
              supportsMultiCam: true,
              supportsHdr: true,
              supportsRaw: false,
              maxConcurrentSessions: 2,
            ).encodeWire(capW);
            final devW = WireWriter()..putU32(0);
            return <String, Object?>{
              'capabilities': capW.toBytes(),
              'cameraPermission': CameraPermissionState.granted.rawValue,
              'audioPermission': CameraPermissionState.granted.rawValue,
              'devices': devW.toBytes(),
              'formats': <String, Uint8List>{},
            };
          case 'openSession':
            return <String, Object?>{'status': 0, 'sessionId': 5, 'textureId': 42, 'width': 1280, 'height': 720};
          default:
            return null;
        }
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    final registry = FlutterCameraTextureRegistry(channel: channel);
    final adapter = FlutterCameraChannelAdapter(textureRegistry: registry, channel: channel);
    final host = DartCameraHost(adapter: adapter);
    final surf = nvSurfaceToken(surfaceId: 33);

    await adapter.refreshHardwareState();
    expect(host.capabilities(surf).hasCamera, isTrue);
    expect(host.checkPermission(surf, true), CameraPermissionState.granted);

    final sid = await host.openSession(
      surf,
      const CameraSessionConfig(
        deviceId: '0',
        position: CameraPosition.back,
        lensKind: CameraLensKind.wide,
        formatId: null,
        constraints: <CameraConstraint>[],
        enablePhoto: true,
        enableVideo: true,
        enableAudio: false,
        enableFrameProcessor: false,
        targetFps: 30,
        zoom: 1,
        torch: CameraTorchMode.off,
        stabilization: CameraStabilizationMode.off,
        active: true,
        enableHdr: false,
        enableMultiCam: false,
        photoQualityPrioritization: CameraPhotoQualityPrioritization.balanced,
        maxPhotoDimensions: null,
        barcodeScan: BarcodeScanConfig(enabled: false, formats: <BarcodeFormat>[], throttleMs: 0),
      ),
    );
    expect(sid, 5);
    expect(registry.textureIdFor(5), 42);

    host.rampZoom(surf, sid, 3.0, 2.0);
    host.setManualExposure(surf, sid, 400.0, 10000000);
    host.setWhiteBalance(surf, sid, CameraWhiteBalanceMode.manual, 5600.0, 0.0);
    host.set3aLock(surf, sid, true, true, false);
    host.onSurfaceTeardown(surf);
    expect(registry.textureIdFor(5), isNull);

    await Future<void>.delayed(Duration.zero);
    final names = recordedCalls.map((c) => c.method).toList();
    expect(
      names,
      containsAll(<String>[
        'refreshState',
        'openSession',
        'rampZoom',
        'setManualExposure',
        'setWhiteBalance',
        'set3aLock',
        'onSurfaceTeardown',
      ]),
    );

    // Verify exact PlatformException -> DirectException status mapping and sync validation.
    final mappedUnsupported = FlutterCameraChannelAdapter.mapPlatformException(
      PlatformException(code: 'NV_${ModStatus.unsupported.code}', message: 'raw unsupported'),
    );
    expect(mappedUnsupported.statusCode, ModStatus.unsupported.code);
    final mappedInvalid = FlutterCameraChannelAdapter.mapPlatformException(
      PlatformException(code: 'NV_${ModStatus.invalidArg.code}', message: 'bad arg'),
    );
    expect(mappedInvalid.statusCode, ModStatus.invalidArg.code);

    // Sync controls validate unknown/foreign session synchronously.
    expect(
      () => host.setZoom(surf, 999, 2.0),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.notFound.code)),
    );
    expect(
      () => host.setZoom(surf, 5, -1.0),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    adapter.dispose();
  });

  test('FlutterCameraChannelAdapter propagates requestId into cancel, preserves camera perm, and clears recordingActive on error', () async {
    const channel = MethodChannel('io.github.nativeview.camera/flutter_reqid_test');
    final calls = <MethodCall>[];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async {
        calls.add(call);
        switch (call.method) {
          case 'requestPermission':
            final args = call.arguments as Map<Object?, Object?>;
            final includeAudio = args['includeAudio'] as bool? ?? false;
            return includeAudio ? CameraPermissionState.denied.rawValue : CameraPermissionState.granted.rawValue;
          case 'openSession':
            return <String, Object?>{'status': 0, 'sessionId': 9, 'textureId': 77};
          case 'startRecording':
            return null;
          case 'stopRecording':
            throw PlatformException(code: 'NV_${ModStatus.ioError.code}', message: 'disk error');
          default:
            return null;
        }
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    final registry = FlutterCameraTextureRegistry(channel: channel);
    final adapter = FlutterCameraChannelAdapter(textureRegistry: registry, channel: channel);
    final surf = nvSurfaceToken(surfaceId: 12, reloadGen: 3);

    // Camera-only granted, then combined audio+camera denied -> camera-only permission MUST remain granted.
    expect(await adapter.requestPermission(surf, false, requestId: 4001), CameraPermissionState.granted);
    expect(await adapter.requestPermission(surf, true, requestId: 4002), CameraPermissionState.denied);
    expect(adapter.checkPermission(surf, false), CameraPermissionState.granted);
    expect(adapter.checkPermission(surf, true), CameraPermissionState.denied);

    final sid = await adapter.openSession(
      surf,
      const CameraSessionConfig(
        deviceId: '0',
        position: CameraPosition.back,
        lensKind: CameraLensKind.wide,
        formatId: null,
        constraints: <CameraConstraint>[],
        enablePhoto: true,
        enableVideo: true,
        enableAudio: false,
        enableFrameProcessor: false,
        targetFps: 30,
        zoom: 1,
        torch: CameraTorchMode.off,
        stabilization: CameraStabilizationMode.off,
        active: true,
        enableHdr: false,
        enableMultiCam: false,
        photoQualityPrioritization: CameraPhotoQualityPrioritization.balanced,
        maxPhotoDimensions: null,
        barcodeScan: BarcodeScanConfig(enabled: false, formats: <BarcodeFormat>[], throttleMs: 0),
      ),
      requestId: 4003,
    );
    await adapter.startRecording(
      surf,
      sid,
      const RecordingOptions(
        outputPath: '/tmp/clip.mp4',
        enableAudio: false,
        maxDurationMs: 0,
        maxFileSizeBytes: 0,
        videoBitrateBps: 0,
      ),
      requestId: 4004,
    );
    adapter.cancel(4004);
    await expectLater(
      adapter.stopRecording(surf, sid, requestId: 4005),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.ioError.code)),
    );
    // recordingActive MUST be cleared in finally so pauseRecording rejects as no active recording.
    expect(
      () => adapter.pauseRecording(surf, sid),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    await Future<void>.delayed(Duration.zero);
    Map<Object?, Object?> argsOf(String method, [int index = 0]) =>
        calls.where((c) => c.method == method).elementAt(index).arguments as Map<Object?, Object?>;
    expect(argsOf('requestPermission', 0)['requestId'], 4001);
    expect(argsOf('requestPermission', 1)['requestId'], 4002);
    expect(argsOf('openSession')['requestId'], 4003);
    expect(argsOf('startRecording')['requestId'], 4004);
    expect(argsOf('cancel')['requestId'], 4004);
    expect(argsOf('stopRecording')['requestId'], 4005);
    adapter.dispose();
  });

  test('FlutterCameraChannelAdapter takeSnapshot encodes wire options, decodes CapturedPhoto, and enforces isolation', () async {
    const channel = MethodChannel('io.github.nativeview.camera/flutter_snapshot_test');
    final calls = <MethodCall>[];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async {
        calls.add(call);
        switch (call.method) {
          case 'openSession':
            return <String, Object?>{'status': 0, 'sessionId': 11, 'textureId': 88};
          case 'takeSnapshot':
            final args = call.arguments as Map<Object?, Object?>;
            final optsReader = WireReader(args['optsWire'] as Uint8List);
            final opts = SnapshotOptions.decodeWire(optsReader);
            optsReader.requireEnd();
            if (opts.format != PhotoCaptureFormat.jpeg) {
              throw PlatformException(code: 'NV_${ModStatus.unsupported.code}', message: 'raw unsupported');
            }
            final w = WireWriter();
            CapturedPhoto(
              filePath: opts.outputPath ?? '/tmp/flutter_snap.jpg',
              width: 1280,
              height: 720,
              orientationDeg: 90,
              isMirrored: true,
              timestampNs: 987654,
              rawFilePath: null,
              iso: 0.0,
              exposureDurationNs: 0,
              apertureFNumber: 0.0,
              focalLengthMm: 0.0,
            ).encodeWire(w);
            return w.toBytes();
          default:
            return null;
        }
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    final registry = FlutterCameraTextureRegistry(channel: channel);
    final adapter = FlutterCameraChannelAdapter(textureRegistry: registry, channel: channel);
    final host = DartCameraHost(adapter: adapter);
    final surf = nvSurfaceToken(surfaceId: 50, reloadGen: 1);
    final otherSurf = nvSurfaceToken(surfaceId: 51, reloadGen: 1);

    final sid = await host.openSession(
      surf,
      const CameraSessionConfig(
        deviceId: '0',
        position: CameraPosition.front,
        lensKind: CameraLensKind.wide,
        formatId: null,
        constraints: <CameraConstraint>[],
        enablePhoto: true,
        enableVideo: false,
        enableAudio: false,
        enableFrameProcessor: false,
        targetFps: 30,
        zoom: 1,
        torch: CameraTorchMode.off,
        stabilization: CameraStabilizationMode.off,
        active: true,
        enableHdr: false,
        enableMultiCam: false,
        photoQualityPrioritization: CameraPhotoQualityPrioritization.balanced,
        maxPhotoDimensions: null,
        barcodeScan: BarcodeScanConfig(enabled: true, formats: <BarcodeFormat>[BarcodeFormat.qr], throttleMs: 250),
      ),
    );

    final snap = await host.takeSnapshot(
      surf,
      sid,
      const SnapshotOptions(quality: 85, outputPath: '/tmp/fl_snap.jpg', format: PhotoCaptureFormat.jpeg),
      requestId: 777,
    );
    expect(snap.filePath, '/tmp/fl_snap.jpg');
    expect(snap.width, 1280);
    expect(snap.height, 720);
    expect(snap.orientationDeg, 90);
    expect(snap.isMirrored, isTrue);
    expect(snap.iso, 0.0);
    expect(snap.exposureDurationNs, 0);

    final snapCall = calls.singleWhere((c) => c.method == 'takeSnapshot');
    final snapArgs = snapCall.arguments as Map<Object?, Object?>;
    expect(snapArgs['sessionId'], sid);
    expect(snapArgs['requestId'], 777);

    // RAW snapshot surfaces ModStatus.unsupported from platform channel.
    await expectLater(
      host.takeSnapshot(
        surf,
        sid,
        const SnapshotOptions(quality: 85, outputPath: null, format: PhotoCaptureFormat.rawDng),
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );

    // Foreign surface token rejected before hitting platform channel.
    await expectLater(
      host.takeSnapshot(
        otherSurf,
        sid,
        const SnapshotOptions(quality: 85, outputPath: null, format: PhotoCaptureFormat.jpeg),
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.notFound.code)),
    );

    // Native onBarcodeDetected callback forwards BarcodeDetected through DartCameraHost.
    final detectedEvents = <(String, int, Map<String, Object?>)>[];
    host.eventTap = (name, surfaceId, fields) => detectedEvents.add((name, surfaceId, fields));
    final codec = const StandardMethodCodec();
    await TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onBarcodeDetected', <String, Object?>{
          'surfaceId': surf.surfaceId,
          'reloadGen': surf.reloadGen,
          'sessionId': sid,
          'format': BarcodeFormat.qr.rawValue,
          'value': 'nv://pair?host=192.168.1.5&quic=8091&wss=8092&token=abc',
          'x': 0.1,
          'y': 0.2,
          'width': 0.5,
          'height': 0.4,
        }),
      ),
      (_) {},
    );
    expect(detectedEvents, hasLength(1));
    expect(detectedEvents.single.$1, 'barcode_detected');
    expect(detectedEvents.single.$2, surf.surfaceId);
    expect(detectedEvents.single.$3['sessionId'], sid);
    expect(detectedEvents.single.$3['format'], BarcodeFormat.qr);
    expect(detectedEvents.single.$3['value'], 'nv://pair?host=192.168.1.5&quic=8091&wss=8092&token=abc');
    adapter.dispose();
  });
}
