import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  CameraClient,
  CameraEvents,
  CameraLensKind,
  CameraMethods,
  CameraPosition,
  CameraSessionState,
  PhotoCaptureFormat,
  CameraPhotoQualityPrioritization,
  CameraStabilizationMode,
  CameraTorchMode,
  CameraFlashMode,
  decodeCameraSessionConfigWire,
  decodePhotoCaptureOptionsWire,
  encodeCameraCapabilitiesWire,
  encodeCameraDeviceInfoWire,
  encodeCapturedPhotoWire,
} from '../index.ts';

class StubCameraTransport implements NvServiceTransport {
  readonly closedSessions: number[] = [];
  private readonly pendingEvents: NvRawHostEvent[] = [];

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== CameraClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    if (methodId === CameraMethods.capabilities) {
      const w = new _nv.WireWriter();
      encodeCameraCapabilitiesWire(w, {
        hasCamera: true,
        supportsPhoto: true,
        supportsVideoRecording: true,
        supportsTorch: false,
        supportsMultiCam: false,
        supportsHdr: true,
        supportsRaw: false,
        maxConcurrentSessions: 1,
      });
      return w.toBytes();
    }
    if (methodId === CameraMethods.listDevices) {
      const w = new _nv.WireWriter();
      w.putU32(1);
      encodeCameraDeviceInfoWire(w, {
        id: 'ts-back',
        name: 'TS Stub Wide',
        position: CameraPosition.Back,
        lensKind: CameraLensKind.Wide,
        hasFlash: true,
        hasTorch: false,
        isMultiCam: false,
        minZoom: 1,
        maxZoom: 8,
        neutralZoom: 1,
        minExposureBias: -2,
        maxExposureBias: 2,
        sensorOrientationDeg: 0,
        minIso: 50,
        maxIso: 3200,
        minExposureDurationNs: 1_000_000n,
        maxExposureDurationNs: 100_000_000n,
        supportsManual3a: false,
        supportsWbGains: false,
        supportsRaw: false,
        virtualSwitchOverZoomFactors: [],
      });
      return w.toBytes();
    }
    if (methodId === CameraMethods.closeSession) {
      const r = new _nv.WireReader(request);
      const sid = r.readU32();
      r.requireEnd();
      this.closedSessions.push(sid);
      return new Uint8Array(0);
    }
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    if (methodId === CameraMethods.openSession) {
      const r = new _nv.WireReader(request);
      const cfg = decodeCameraSessionConfigWire(r);
      r.requireEnd();
      if (cfg.deviceId === 'missing') {
        throw new _nv.DirectError(_nv.ModStatus.NotFound, 'device missing');
      }
      const ew = new _nv.WireWriter();
      ew.putU32(11);
      ew.putU8(CameraSessionState.Active);
      this.pendingEvents.push({
        serviceId,
        eventId: CameraEvents.sessionStateChanged,
        flags: 0,
        payload: ew.toBytes(),
      });
      const w = new _nv.WireWriter();
      w.putU32(11);
      return w.toBytes();
    }
    if (methodId === CameraMethods.takePhoto) {
      const r = new _nv.WireReader(request);
      const sid = r.readU32();
      decodePhotoCaptureOptionsWire(r);
      r.requireEnd();
      if (sid !== 11) throw new _nv.DirectError(_nv.ModStatus.NotFound, 'bad session');
      const w = new _nv.WireWriter();
      encodeCapturedPhotoWire(w, {
        filePath: '/tmp/ts_cam.jpg',
        width: 1920,
        height: 1080,
        orientationDeg: 0,
        isMirrored: false,
        timestampNs: 42n,
        rawFilePath: null,
        iso: 100,
        exposureDurationNs: 10_000_000n,
        apertureFNumber: 1.8,
        focalLengthMm: 26,
      });
      return w.toBytes();
    }
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(serviceId: number): AsyncIterable<NvRawHostEvent> {
    for (const ev of this.pendingEvents) {
      if (ev.serviceId === serviceId) yield ev;
    }
  }
}

test('CameraClient.fromTransport round-trips capabilities, session, photo, events, and errors', async () => {
  const tx = new StubCameraTransport();
  const client = CameraClient.fromTransport(tx);

  const caps = client.capabilities();
  assert.equal(caps.hasCamera, true);
  assert.equal(caps.supportsPhoto, true);

  const devices = client.listDevices();
  assert.equal(devices.length, 1);
  assert.equal(devices[0].id, 'ts-back');

  const sid = await client.openSession({
    deviceId: 'ts-back',
    position: CameraPosition.Back,
    lensKind: CameraLensKind.Wide,
    formatId: null,
    constraints: [],
    enablePhoto: true,
    enableVideo: false,
    enableAudio: false,
    enableFrameProcessor: false,
    targetFps: 30,
    zoom: 1,
    torch: CameraTorchMode.Off,
    stabilization: CameraStabilizationMode.Off,
    active: true,
    enableHdr: false,
    enableMultiCam: false,
    photoQualityPrioritization: CameraPhotoQualityPrioritization.Balanced,
    maxPhotoDimensions: null,
    barcodeScan: { enabled: false, formats: [], throttleMs: 0 },
  });
  assert.equal(sid, 11);

  const photo = await client.takePhoto(sid, {
    flash: CameraFlashMode.Off,
    quality: 90,
    enableHdr: false,
    enableShutterSound: false,
    outputPath: null,
    format: PhotoCaptureFormat.Jpeg,
    preserveExif: true,
  });
  assert.equal(photo.width, 1920);
  assert.equal(photo.height, 1080);
  assert.equal(photo.filePath, '/tmp/ts_cam.jpg');

  let seenState: CameraSessionState | null = null;
  for await (const ev of client.sessionStateChanged()) {
    seenState = ev.state;
    break;
  }
  assert.equal(seenState, CameraSessionState.Active);

  await assert.rejects(
    async () =>
      client.openSession({
        deviceId: 'missing',
        position: CameraPosition.Back,
        lensKind: CameraLensKind.Wide,
        formatId: null,
        constraints: [],
        enablePhoto: true,
        enableVideo: false,
        enableAudio: false,
        enableFrameProcessor: false,
        targetFps: 30,
        zoom: 1,
        torch: CameraTorchMode.Off,
        stabilization: CameraStabilizationMode.Off,
        active: true,
        enableHdr: false,
        enableMultiCam: false,
        photoQualityPrioritization: CameraPhotoQualityPrioritization.Balanced,
        maxPhotoDimensions: null,
        barcodeScan: { enabled: false, formats: [], throttleMs: 0 },
      }),
    (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.NotFound,
  );

  client.closeSession(sid);
  assert.deepEqual(tx.closedSessions, [11]);
});
