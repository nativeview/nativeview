import test from 'node:test';
import assert from 'node:assert/strict';
import { createSensorsHost, deviceOrientationToQuaternion } from './host.js';

const rt = {
  Unsupported: -1,
  InvalidArg: -4,
  NotFound: -5,
  PermissionDenied: -7,
  fail: (code, msg) => Object.assign(new Error(`${code}:${msg}`), { code }),
};

test('iOS Safari requestPermission, DeviceMotion/DeviceOrientation fallback, throttling, and unsubscribe cleanup', async () => {
  const win = new EventTarget();
  globalThis.window = win;
  delete globalThis.Accelerometer;
  delete globalThis.Gyroscope;
  delete globalThis.Magnetometer;
  delete globalThis.AbsoluteOrientationSensor;
  delete globalThis.RelativeOrientationSensor;

  let motionRequested = 0;
  let orientRequested = 0;
  globalThis.DeviceMotionEvent = { requestPermission: async () => { motionRequested++; return 'granted'; } };
  globalThis.DeviceOrientationEvent = { requestPermission: async () => { orientRequested++; return 'granted'; } };

  const vec3s = [];
  const attitudes = [];
  const host = createSensorsHost({
    vec3: (id, kind, sample) => vec3s.push([id, kind, sample]),
    attitude: (id, sample) => attitudes.push([id, sample]),
    pedometer() {},
  }, rt);

  assert.equal(host.capabilities().pedometer, false);
  assert.equal(host.availability(0), 2); // PermissionRequired
  assert.throws(() => host.subscribe(0, 20), /-7:/);

  assert.equal(await host.requestPermission(0), 1);
  assert.equal(await host.requestPermission(3), 1);
  assert.equal(motionRequested, 1);
  assert.equal(orientRequested, 1);

  const accelId = host.subscribe(0, 50);
  const orientId = host.subscribe(3, 50);

  const makeEvent = (name, ts, props) => {
    const ev = Object.assign(new Event(name), props);
    Object.defineProperty(ev, 'timeStamp', { value: ts });
    return ev;
  };
  win.dispatchEvent(makeEvent('devicemotion', 100, {
    accelerationIncludingGravity: { x: 0.5, y: -9.8, z: 0.1 },
  }));
  win.dispatchEvent(makeEvent('devicemotion', 110, {
    accelerationIncludingGravity: { x: 9.0, y: 0.0, z: 0.0 },
  }));
  win.dispatchEvent(makeEvent('devicemotion', 160, {
    accelerationIncludingGravity: { x: 1.0, y: -9.7, z: 0.2 },
  }));
  assert.equal(vec3s.length, 2);
  assert.equal(vec3s[0][0], accelId);
  assert.equal(vec3s[0][2].x, 0.5);

  win.dispatchEvent(makeEvent('deviceorientation', 200, { alpha: 90, beta: 0, gamma: 0 }));
  assert.equal(attitudes.length, 1);
  assert.equal(attitudes[0][0], orientId);
  const q = attitudes[0][1];
  const norm = Math.hypot(q.qx, q.qy, q.qz, q.qw);
  assert.ok(Math.abs(norm - 1.0) < 1e-6);

  host.unsubscribe(accelId);
  win.dispatchEvent(makeEvent('devicemotion', 300, {
    accelerationIncludingGravity: { x: 2.0, y: 2.0, z: 2.0 },
  }));
  assert.equal(vec3s.length, 2);
  host.dispose();
});

test('Generic Sensor API, setInterval frequency restart, and Euler quaternion math', () => {
  let stopped = 0;
  const frequencies = [];
  class FakeAccel extends EventTarget {
    constructor(opts) { super(); frequencies.push(opts?.frequency); this.x = 1; this.y = 2; this.z = 3; this.timestamp = 1000; }
    start() { this.dispatchEvent(new Event('reading')); }
    stop() { stopped++; }
  }
  globalThis.Accelerometer = FakeAccel;
  const seen = [];
  const host = createSensorsHost({ vec3: (id, kind, s) => seen.push([id, kind, s]), attitude() {}, pedometer() {} }, rt);
  const sub = host.subscribe(0, 20);
  assert.equal(seen.length, 1);
  assert.equal(seen[0][2].z, 3);
  assert.deepEqual(frequencies, [50]);
  host.setInterval(sub, 100);
  assert.equal(stopped, 1);
  assert.deepEqual(frequencies, [50, 10]);
  assert.equal(seen.length, 2);
  host.unsubscribe(sub);
  assert.equal(stopped, 2);
  delete globalThis.Accelerometer;

  const idQ = deviceOrientationToQuaternion(0, 0, 0, 42n);
  assert.equal(idQ.qw, 1);
  assert.equal(idQ.timestampNs, 42n);
});
