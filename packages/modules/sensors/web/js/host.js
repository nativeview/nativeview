// @ts-check
/** @typedef {import('../ts/sensors_hybrid.generated.js').SensorKind} SensorKind */
/** @typedef {import('../ts/sensors_hybrid.generated.js').SensorAvailability} SensorAvailability */
/** @typedef {import('../ts/sensors_hybrid.generated.js').SensorCapabilities} SensorCapabilities */
/** @typedef {import('../ts/sensors_hybrid.generated.js').Vec3Sample} Vec3Sample */
/** @typedef {import('../ts/sensors_hybrid.generated.js').AttitudeSample} AttitudeSample */

const DEG_TO_RAD = Math.PI / 180;

/** Convert W3C DeviceOrientation ZXY Euler degrees (alpha, beta, gamma) to a unit quaternion.
 * @param {number} alphaDeg @param {number} betaDeg @param {number} gammaDeg @param {bigint} tsNs @returns {AttitudeSample} */
export function deviceOrientationToQuaternion(alphaDeg, betaDeg, gammaDeg, tsNs) {
  const z = (alphaDeg || 0) * DEG_TO_RAD * 0.5;
  const x = (betaDeg || 0) * DEG_TO_RAD * 0.5;
  const y = (gammaDeg || 0) * DEG_TO_RAD * 0.5;
  const cX = Math.cos(x), sX = Math.sin(x);
  const cY = Math.cos(y), sY = Math.sin(y);
  const cZ = Math.cos(z), sZ = Math.sin(z);
  return {
    qx: sX * cY * cZ - cX * sY * sZ,
    qy: cX * sY * cZ + sX * cY * sZ,
    qz: cX * cY * sZ + sX * sY * cZ,
    qw: cX * cY * cZ - sX * sY * sZ,
    timestampNs: tsNs,
  };
}

/** @type {import('../ts/sensors_hybrid.generated.js').CreateSensorsHost} */
export const createSensorsHost = (events, rt) => {
  const g = /** @type {any} */ (globalThis);
  const target = g.window ?? g;
  const hasMotionEvent = typeof g.DeviceMotionEvent !== 'undefined';
  const hasOrientEvent = typeof g.DeviceOrientationEvent !== 'undefined';
  const hasAccelApi = typeof g.Accelerometer === 'function';
  const hasGyroApi = typeof g.Gyroscope === 'function';
  const hasMagApi = typeof g.Magnetometer === 'function';
  const hasOrientApi = typeof g.AbsoluteOrientationSensor === 'function' || typeof g.RelativeOrientationSensor === 'function';

  let motionGranted = typeof g.DeviceMotionEvent?.requestPermission === 'function' ? 'prompt' : 'granted';
  let orientGranted = typeof g.DeviceOrientationEvent?.requestPermission === 'function' ? 'prompt' : 'granted';
  let nextSubId = 1;
  let disposed = false;

  /** @type {Map<number, { kind: SensorKind, intervalMs: number, lastMs: number, stop: () => void }>} */
  const subs = new Map();

  /** @returns {SensorCapabilities} */
  const capabilities = () => ({
    accelerometer: hasAccelApi || hasMotionEvent,
    gyroscope: hasGyroApi || hasMotionEvent,
    magnetometer: hasMagApi,
    attitude: hasOrientApi || hasOrientEvent,
    pedometer: false,
    reserved0: 0, reserved1: 0, reserved2: 0,
  });

  /** @param {SensorKind} kind @returns {SensorAvailability} */
  function availability(kind) {
    const c = capabilities();
    const supported = (kind === 0 && c.accelerometer) || (kind === 1 && c.gyroscope) ||
                      (kind === 2 && c.magnetometer) || (kind === 3 && c.attitude);
    if (!supported) return 0;
    if ((kind === 0 || kind === 1) && !hasAccelApi && !hasGyroApi) {
      return motionGranted === 'granted' ? 1 : motionGranted === 'denied' ? 3 : 2;
    }
    if (kind === 3 && !hasOrientApi) {
      return orientGranted === 'granted' ? 1 : orientGranted === 'denied' ? 3 : 2;
    }
    return 1;
  }

  /** @param {number} ms */
  function normalizeInterval(ms) {
    if (ms === 0) return 20;
    if (!Number.isInteger(ms) || ms < 1 || ms > 60000) throw rt.fail(rt.InvalidArg, 'intervalMs out of range');
    return ms;
  }

  /** @param {SensorKind} kind @param {number} subId @param {number} intervalMs */
  function startStream(kind, subId, intervalMs) {
    const freq = Math.min(100, Math.max(1, 1000 / intervalMs));
    const nowNs = () => BigInt(Math.trunc((g.performance?.now?.() ?? Date.now()) * 1e6));

    // Prefer W3C Generic Sensor API when constructed cleanly.
    const GenericCtor = kind === 0 ? g.Accelerometer : kind === 1 ? g.Gyroscope : kind === 2 ? g.Magnetometer :
      (g.AbsoluteOrientationSensor ?? g.RelativeOrientationSensor);
    if (typeof GenericCtor === 'function') {
      try {
        const sensor = new GenericCtor({ frequency: freq });
        const onReading = () => {
          const entry = subs.get(subId);
          if (disposed || !entry) return;
          const nowMs = g.performance?.now?.() ?? Date.now();
          if (nowMs - entry.lastMs < entry.intervalMs * 0.9) return;
          entry.lastMs = nowMs;
          const ts = BigInt(Math.trunc((sensor.timestamp ?? nowMs) * 1e6));
          if (kind === 3 && Array.isArray(sensor.quaternion) && sensor.quaternion.length >= 4) {
            const [qx, qy, qz, qw] = sensor.quaternion;
            events.attitude(subId, { qx, qy, qz, qw, timestampNs: ts });
          } else if (kind <= 2) {
            events.vec3(subId, kind, { x: sensor.x ?? 0, y: sensor.y ?? 0, z: sensor.z ?? 0, timestampNs: ts });
          }
        };
        sensor.addEventListener('reading', onReading);
        sensor.start();
        return () => { sensor.removeEventListener('reading', onReading); try { sensor.stop(); } catch {} };
      } catch {
        // Fall through to DeviceMotionEvent / DeviceOrientationEvent when SecurityError/FeaturePolicy blocks Generic Sensor.
      }
    }

    if ((kind === 0 || kind === 1) && hasMotionEvent) {
      /** @param {any} ev */
      const handler = ev => {
        const entry = subs.get(subId);
        if (disposed || !entry) return;
        const nowMs = ev.timeStamp ?? (g.performance?.now?.() ?? Date.now());
        if (nowMs - entry.lastMs < entry.intervalMs * 0.9) return;
        entry.lastMs = nowMs;
        if (kind === 0 && ev.accelerationIncludingGravity) {
          const a = ev.accelerationIncludingGravity;
          events.vec3(subId, 0, { x: a.x ?? 0, y: a.y ?? 0, z: a.z ?? 0, timestampNs: nowNs() });
        } else if (kind === 1 && ev.rotationRate) {
          const r = ev.rotationRate;
          events.vec3(subId, 1, { x: (r.beta ?? 0) * DEG_TO_RAD, y: (r.gamma ?? 0) * DEG_TO_RAD,
            z: (r.alpha ?? 0) * DEG_TO_RAD, timestampNs: nowNs() });
        }
      };
      target.addEventListener?.('devicemotion', handler);
      return () => target.removeEventListener?.('devicemotion', handler);
    }

    if (kind === 3 && hasOrientEvent) {
      /** @param {any} ev */
      const handler = ev => {
        const entry = subs.get(subId);
        if (disposed || !entry) return;
        const nowMs = ev.timeStamp ?? (g.performance?.now?.() ?? Date.now());
        if (nowMs - entry.lastMs < entry.intervalMs * 0.9) return;
        entry.lastMs = nowMs;
        events.attitude(subId, deviceOrientationToQuaternion(ev.alpha, ev.beta, ev.gamma, nowNs()));
      };
      target.addEventListener?.('deviceorientation', handler);
      return () => target.removeEventListener?.('deviceorientation', handler);
    }

    throw rt.fail(rt.Unsupported, 'Sensor API unavailable');
  }

  return {
    capabilities,
    availability,
    async requestPermission(kind) {
      const avail = availability(kind);
      if (avail === 0 || avail === 1) return avail;
      try {
        if ((kind === 0 || kind === 1) && typeof g.DeviceMotionEvent?.requestPermission === 'function') {
          const res = await g.DeviceMotionEvent.requestPermission();
          motionGranted = res === 'granted' ? 'granted' : 'denied';
          return motionGranted === 'granted' ? 1 : 3;
        }
        if (kind === 3 && typeof g.DeviceOrientationEvent?.requestPermission === 'function') {
          const res = await g.DeviceOrientationEvent.requestPermission();
          orientGranted = res === 'granted' ? 'granted' : 'denied';
          return orientGranted === 'granted' ? 1 : 3;
        }
      } catch {
        return 3;
      }
      return avail;
    },
    subscribe(kind, intervalMs) {
      const norm = normalizeInterval(intervalMs);
      const avail = availability(kind);
      if (avail === 0) throw rt.fail(rt.Unsupported, 'Sensor unsupported');
      if (avail !== 1) throw rt.fail(rt.PermissionDenied, 'Sensor permission required');
      const subId = nextSubId++;
      const entry = { kind, intervalMs: norm, lastMs: -Infinity, stop: () => {} };
      subs.set(subId, entry);
      try {
        entry.stop = startStream(kind, subId, norm);
      } catch (e) {
        subs.delete(subId);
        throw e;
      }
      return subId;
    },
    setInterval(subId, intervalMs) {
      if (subId === 0) throw rt.fail(rt.InvalidArg, 'subscriptionId == 0');
      const norm = normalizeInterval(intervalMs);
      const entry = subs.get(subId);
      if (!entry) throw rt.fail(rt.NotFound, 'Unknown subscription');
      entry.stop();
      entry.intervalMs = norm;
      entry.lastMs = -Infinity;
      entry.stop = startStream(entry.kind, subId, norm);
    },
    unsubscribe(subId) {
      if (subId === 0) throw rt.fail(rt.InvalidArg, 'subscriptionId == 0');
      const entry = subs.get(subId);
      if (!entry) throw rt.fail(rt.NotFound, 'Unknown subscription');
      subs.delete(subId);
      entry.stop();
    },
    dispose() {
      disposed = true;
      for (const entry of subs.values()) entry.stop();
      subs.clear();
    },
  };
};
