import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  CameraClient,
  CameraFlashMode,
  CameraLensKind,
  CameraMethods,
  CameraPhotoQualityPrioritization,
  CameraPosition,
  CameraStabilizationMode,
  CameraTorchMode,
  PhotoCaptureFormat,
  encodeCameraCapabilitiesWire,
  encodeCameraDeviceInfoWire,
  encodeCapturedPhotoWire,
} from '../../js/index.ts';

class DemoCameraTransport implements NvServiceTransport {
  invokeSync(_serviceId: number, methodId: number): Uint8Array {
    if (methodId === CameraMethods.capabilities) {
      const w = new _nv.WireWriter();
      encodeCameraCapabilitiesWire(w, {
        hasCamera: true,
        supportsPhoto: true,
        supportsVideoRecording: true,
        supportsTorch: false,
        supportsMultiCam: false,
        supportsHdr: false,
        supportsRaw: false,
        maxConcurrentSessions: 1,
      });
      return w.toBytes();
    }
    if (methodId === CameraMethods.listDevices) {
      const w = new _nv.WireWriter();
      w.putU32(1);
      encodeCameraDeviceInfoWire(w, {
        id: 'back-wide',
        name: 'Back Wide',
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
    if (methodId === CameraMethods.closeSession) return new Uint8Array(0);
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unsupported');
  }

  async invokeAsync(serviceId: number, methodId: number): Promise<Uint8Array> {
    if (methodId === CameraMethods.openSession) {
      const w = new _nv.WireWriter();
      w.putU32(1);
      return w.toBytes();
    }
    if (methodId === CameraMethods.takePhoto) {
      const w = new _nv.WireWriter();
      encodeCapturedPhotoWire(w, {
        filePath: '/tmp/demo.jpg',
        width: 1920,
        height: 1080,
        orientationDeg: 0,
        isMirrored: false,
        timestampNs: 1n,
        rawFilePath: null,
        iso: 100,
        exposureDurationNs: 10_000_000n,
        apertureFNumber: 1.8,
        focalLengthMm: 26,
      });
      return w.toBytes();
    }
    return this.invokeSync(serviceId, methodId);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

async function main(): Promise<void> {
  _nv.NvServiceRegistry.setDefaultTransport(new DemoCameraTransport());
  // #region quickstart
  const camera = new CameraClient();
  const caps = camera.capabilities();
  const devices = camera.listDevices();

  const sid = await camera.openSession({
    deviceId: devices[0].id,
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
  const photo = await camera.takePhoto(sid, {
    flash: CameraFlashMode.Off,
    quality: 90,
    enableHdr: false,
    enableShutterSound: false,
    outputPath: null,
    format: PhotoCaptureFormat.Jpeg,
    preserveExif: true,
  });
  camera.closeSession(sid);
  // #endregion quickstart

  if (!caps.hasCamera || devices.length === 0) throw new Error('expected camera');
  if (photo.width !== 1920 || photo.height !== 1080) throw new Error('unexpected photo size');
  console.log(`TypeScript CameraClient example passed: ${devices[0].name} ${photo.width}x${photo.height}`);
}

await main();
