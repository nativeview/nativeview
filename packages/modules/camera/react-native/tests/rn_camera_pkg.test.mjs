import test from "node:test";
import assert from "node:assert/strict";

import {
  Camera,
  CameraCodecError,
  CameraFacing,
  CameraPixelFormat,
  CameraSession,
  TorchMode,
  decodeCameraCommand,
  decodeCameraProps,
  defaultCameraPreviewProps,
  encodeCameraCommand,
  encodeCameraFrame,
  encodeCameraProps,
  getAvailableCameraDevices,
  useCameraDevice,
} from "../src/index.ts";

test("@nve/camera golden NVE_VIEW_PROPS & NVE_VIEW_COMMAND byte parity and header validation", () => {
  const expectedProps = new Uint8Array([
    ...new TextEncoder().encode("NVE_VIEW_PROPS\0\0"),
    1, 0, 10, 0,
    1, 0, 0,
    2, 0, 2, 1, 0, 0, 0,
    3, 0, 2, 0, 0, 0, 0,
    4, 0, 5, 0x00, 0x00, 0x80, 0x3f,
    5, 0, 2, 30, 0, 0, 0,
    6, 0, 1, 0,
    7, 0, 2, 0, 0, 0, 0,
    8, 0, 1, 0,
    9, 0, 1, 0,
    10, 0, 1, 1,
  ]);
  const encodedProps = encodeCameraProps(defaultCameraPreviewProps());
  assert.deepEqual(encodedProps, expectedProps);
  assert.deepEqual(decodeCameraProps(expectedProps), defaultCameraPreviewProps());

  const badReserved = new Uint8Array(expectedProps);
  badReserved[17] = 1;
  assert.throws(
    () => decodeCameraProps(badReserved),
    (err) => err instanceof CameraCodecError && err.code === "INVALID_ENUM",
  );

  const expectedFocus = new Uint8Array([
    ...new TextEncoder().encode("NVE_VIEW_COMMAND"),
    1, 2, 4, 0,
    5, 0x00, 0x00, 0x80, 0x3e,
    5, 0x00, 0x00, 0x40, 0x3f,
  ]);
  const encodedFocus = encodeCameraCommand({ kind: "focus_point", x: 0.25, y: 0.75 });
  assert.deepEqual(encodedFocus, expectedFocus);
  assert.deepEqual(decodeCameraCommand(expectedFocus), { kind: "focus_point", x: 0.25, y: 0.75 });
});

test("@nve/camera routes to global.__nveCameraInstall native JSI host with binary props/command/NVCF buffers", async () => {
  const receivedProps = [];
  const receivedCommands = [];
  let disposed = false;

  const sampleNvcf = encodeCameraFrame({
    width: 1920,
    height: 1080,
    strideBytes: 1920,
    pixelFormat: CameraPixelFormat.Nv12,
    rotationDeg: 90,
    timestampNs: 4242n,
    nativeHandleId: 9999n,
  });

  const mockDevices = [
    {
      id: "ios-back-0",
      name: "Wide Back",
      facing: "back",
      hasTorch: true,
      minZoom: 0.5,
      maxZoom: 8.0,
      maxFps: 60,
      supportsHdr: true,
      supportedStabilization: ["off", "standard", "cinematic"],
    },
    {
      id: "ios-front-1",
      name: "TrueDepth Front",
      facing: "front",
      hasTorch: false,
      minZoom: 1.0,
      maxZoom: 4.0,
      maxFps: 60,
      supportsHdr: true,
      supportedStabilization: ["off", "standard"],
    },
  ];

  const prevInstall = globalThis.__nveCameraInstall;
  const prevMod = globalThis.__nveCamera;
  try {
    globalThis.__nveCamera = undefined;
    globalThis.__nveCameraInstall = () => ({
      isAvailable: true,
      listDevices: () => mockDevices,
      createSession: () => ({
        state: 2,
        frameCount: 1,
        get isDisposed() {
          return disposed;
        },
        listDevices: () => mockDevices,
        applyProps: () => true,
        applyEncodedProps(ab) {
          assert.ok(ab instanceof ArrayBuffer);
          receivedProps.push(decodeCameraProps(ab));
          return true;
        },
        dispatchCommand(ab) {
          assert.ok(ab instanceof ArrayBuffer);
          receivedCommands.push(decodeCameraCommand(ab));
          return true;
        },
        dispatchEncodedCommand(ab) {
          assert.ok(ab instanceof ArrayBuffer);
          receivedCommands.push(decodeCameraCommand(ab));
          return true;
        },
        start: () => true,
        stop: () => {},
        takePhoto: (opts) => ({
          filePath: "/tmp/native.jpg",
          width: 4032,
          height: 3024,
          quality: opts?.quality ?? 90,
          flashMode: 1,
          timestampNs: 123456,
        }),
        startRecording: () => true,
        stopRecording: () => ({
          outputPath: "/tmp/native.mp4",
          durationMs: 2000,
          width: 1920,
          height: 1080,
          hasAudio: true,
        }),
        lastFrame: () => sampleNvcf.buffer.slice(sampleNvcf.byteOffset, sampleNvcf.byteOffset + 40),
        dispose: () => {
          disposed = true;
        },
      }),
    });

    const devices = await getAvailableCameraDevices();
    assert.equal(devices.length, 2);
    assert.equal(useCameraDevice("front", devices)?.id, "ios-front-1");
    assert.equal(useCameraDevice(CameraFacing.Back, devices)?.id, "ios-back-0");

    const session = new CameraSession();
    assert.equal(session.backend, "native");

    await session.applyProps({
      device: devices[0],
      torch: "on",
      zoom: 2.5,
      fps: 60,
      audio: true,
      isActive: true,
    });
    assert.equal(receivedProps.length, 1);
    assert.equal(receivedProps[0].deviceId, "ios-back-0");
    assert.equal(receivedProps[0].torch, TorchMode.On);
    assert.equal(receivedProps[0].zoom, 2.5);
    assert.equal(receivedProps[0].audioEnabled, true);

    await session.dispatchCommand({ kind: "focus_point", x: 0.5, y: 0.5 });
    assert.equal(receivedCommands.length, 1);
    assert.deepEqual(receivedCommands[0], { kind: "focus_point", x: 0.5, y: 0.5 });

    const photo = await session.takePhoto({ quality: 95, flash: "on" });
    assert.equal(photo.filePath, "/tmp/native.jpg");
    assert.equal(photo.quality, 95);

    const frame = session.lastFrame();
    assert.equal(frame?.width, 1920);
    assert.equal(frame?.nativeHandleId, 9999n);

    const el = Camera({ device: devices[0], zoom: 1.5, isActive: true });
    assert.equal(el.type, "NveCameraPreview");
    assert.equal(decodeCameraProps(el.props.encodedProps).zoom, 1.5);

    await session.dispose();
    assert.equal(session.isDisposed, true);
  } finally {
    globalThis.__nveCameraInstall = prevInstall;
    globalThis.__nveCamera = prevMod;
  }
});

test("@nve/camera throws explicitly when no VisionCamera native bridge is installed", () => {
  const prevInstall = globalThis.__nveCameraInstall;
  const prevMod = globalThis.__nveCamera;
  try {
    globalThis.__nveCamera = undefined;
    globalThis.__nveCameraInstall = undefined;
    assert.throws(() => new CameraSession(), /NVE_CAMERA_NATIVE_UNAVAILABLE/);
  } finally {
    globalThis.__nveCameraInstall = prevInstall;
    globalThis.__nveCamera = prevMod;
  }
});
