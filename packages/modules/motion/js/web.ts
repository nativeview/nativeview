import * as _nv from '@nativeview/host';
import {
  DragAxis,
  MotionClient,
  MotionMethods,
  MotionPreference,
  StepPosition,
  decodeDecaySpecWire,
  decodeDragConfigWire,
  decodeEasingCurveWire,
  decodeKeyframeStopWire,
  decodeMotionPreferenceWire,
  decodeRubberBandSpecWire,
  decodeSpringSpecWire,
  decodeStaggerFromWire,
  decodeTimelineStepInputWire,
  encodeDragStateWire,
  encodeMotionEvalSampleWire,
  encodeMotionTrackSampleWire,
  encodeSpringSpecWire,
  encodeTickResultWire,
  type MotionDirectWasmExports,
} from '../web/ts/motion_hybrid.generated.ts';

export * from '../web/ts/motion_hybrid.generated.ts';

export interface LoadedMotionModule {
  readonly client: MotionClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_motion.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost`, and optionally registers `MotionClient.SERVICE_ID` on a shared
 * `WasmServiceRouter` so `MotionClient.fromTransport(router)` and `MotionClient.fromWasm(...)`
 * execute the exact same Rust `DirectMotionEngine`.
 */
export async function loadMotionWasm(
  source: _nv.WasmModuleSource,
  router: _nv.WasmServiceRouter | null = _nv.getDefaultWasmRouter(),
): Promise<LoadedMotionModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as MotionDirectWasmExports;
  const client = MotionClient.fromWasm(exports, host);
  let unregister: (() => void) | null = null;
  let disposed = false;

  const dispose = (): void => {
    if (disposed) return;
    disposed = true;
    const unreg = unregister;
    unregister = null;
    if (unreg) {
      unreg();
    } else {
      client.dispose();
    }
  };

  if (router) {
    unregister = router.register(MotionClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        const w = new _nv.WireWriter();
        switch (methodId) {
          case MotionMethods.setPreference: {
            const r = new _nv.WireReader(request);
            const pref = decodeMotionPreferenceWire(r);
            r.requireEnd();
            client.setPreference(pref);
            return new Uint8Array(0);
          }
          case MotionMethods.preference: {
            w.putU32(client.preference());
            return w.toBytes();
          }
          case MotionMethods.setPaused: {
            const r = new _nv.WireReader(request);
            const paused = r.readBool();
            r.requireEnd();
            client.setPaused(paused);
            return new Uint8Array(0);
          }
          case MotionMethods.setTimeScale: {
            const r = new _nv.WireReader(request);
            const scale = r.readF32();
            r.requireEnd();
            client.setTimeScale(scale);
            return new Uint8Array(0);
          }
          case MotionMethods.animateSpring: {
            const r = new _nv.WireReader(request);
            const key = r.readStr();
            const spec = decodeSpringSpecWire(r);
            const from = r.readF32(), to = r.readF32(), vel = r.readF32();
            r.requireEnd();
            client.animateSpring(key, spec, from, to, vel);
            return new Uint8Array(0);
          }
          case MotionMethods.animateTimed: {
            const r = new _nv.WireReader(request);
            const key = r.readStr();
            const dur = r.readF32(), del = r.readF32();
            const easing = decodeEasingCurveWire(r);
            const from = r.readF32(), to = r.readF32();
            r.requireEnd();
            client.animateTimed(key, dur, del, easing, from, to);
            return new Uint8Array(0);
          }
          case MotionMethods.setImmediate: {
            const r = new _nv.WireReader(request);
            const key = r.readStr(), val = r.readF32();
            r.requireEnd();
            client.setImmediate(key, val);
            return new Uint8Array(0);
          }
          case MotionMethods.removeTrack: {
            w.putBool(client.removeTrack(_nv.decodeUtf8Strict(request)));
            return w.toBytes();
          }
          case MotionMethods.clear: {
            client.clear();
            return new Uint8Array(0);
          }
          case MotionMethods.tick: {
            const r = new _nv.WireReader(request);
            const dt = r.readF32();
            r.requireEnd();
            encodeTickResultWire(w, client.tick(dt));
            return w.toBytes();
          }
          case MotionMethods.value: {
            const val = client.value(_nv.decodeUtf8Strict(request));
            if (val === null) w.putBool(false);
            else { w.putBool(true); w.putF32(val); }
            return w.toBytes();
          }
          case MotionMethods.velocity: {
            const val = client.velocity(_nv.decodeUtf8Strict(request));
            if (val === null) w.putBool(false);
            else { w.putBool(true); w.putF32(val); }
            return w.toBytes();
          }
          case MotionMethods.hasActive: {
            w.putBool(client.hasActive());
            return w.toBytes();
          }
          case MotionMethods.springFromDurationBounce: {
            const r = new _nv.WireReader(request);
            const dur = r.readF32(), bounce = r.readF32();
            r.requireEnd();
            encodeSpringSpecWire(w, client.springFromDurationBounce(dur, bounce));
            return w.toBytes();
          }
          case MotionMethods.springSettleDurationS: {
            const r = new _nv.WireReader(request);
            const spec = decodeSpringSpecWire(r);
            r.requireEnd();
            w.putF32(client.springSettleDurationS(spec));
            return w.toBytes();
          }
          case MotionMethods.evalSpring: {
            const r = new _nv.WireReader(request);
            const spec = decodeSpringSpecWire(r);
            const from = r.readF32(), to = r.readF32(), vel = r.readF32(), t = r.readF32();
            r.requireEnd();
            encodeMotionEvalSampleWire(w, client.evalSpring(spec, from, to, vel, t));
            return w.toBytes();
          }
          case MotionMethods.evalEasing: {
            const r = new _nv.WireReader(request);
            const easing = decodeEasingCurveWire(r);
            const t = r.readF32();
            r.requireEnd();
            w.putF32(client.evalEasing(easing, t));
            return w.toBytes();
          }
          case MotionMethods.evalDecay: {
            const r = new _nv.WireReader(request);
            const spec = decodeDecaySpecWire(r);
            const pos = r.readF32(), vel = r.readF32(), t = r.readF32();
            r.requireEnd();
            encodeMotionEvalSampleWire(w, client.evalDecay(spec, pos, vel, t));
            return w.toBytes();
          }
          case MotionMethods.decayProjectedDistance: {
            const r = new _nv.WireReader(request);
            const spec = decodeDecaySpecWire(r);
            const vel = r.readF32();
            r.requireEnd();
            w.putF32(client.decayProjectedDistance(spec, vel));
            return w.toBytes();
          }
          case MotionMethods.evalRubberBand: {
            const r = new _nv.WireReader(request);
            const spec = decodeRubberBandSpecWire(r);
            const raw = r.readF32(), vp = r.readF32();
            r.requireEnd();
            w.putF32(client.evalRubberBand(spec, raw, vp));
            return w.toBytes();
          }
          case MotionMethods.evalRubberBandInverse: {
            const r = new _nv.WireReader(request);
            const spec = decodeRubberBandSpecWire(r);
            const vis = r.readF32(), vp = r.readF32();
            r.requireEnd();
            w.putF32(client.evalRubberBandInverse(spec, vis, vp));
            return w.toBytes();
          }
          case MotionMethods.evalKeyframes: {
            const r = new _nv.WireReader(request);
            const n = r.readU32();
            const stops = [];
            for (let i = 0; i < n; i++) stops.push(decodeKeyframeStopWire(r));
            const prog = r.readF32();
            r.requireEnd();
            w.putF32(client.evalKeyframes(stops, prog));
            return w.toBytes();
          }
          case MotionMethods.computeStagger: {
            const r = new _nv.WireReader(request);
            const count = r.readU32(), delayMs = r.readU32(), startDelayMs = r.readU32();
            const from = decodeStaggerFromWire(r);
            r.requireEnd();
            const out = client.computeStagger(count, delayMs, startDelayMs, from);
            w.putU32(out.length);
            for (const d of out) w.putU32(d);
            return w.toBytes();
          }
          case MotionMethods.evaluateTimeline: {
            const r = new _nv.WireReader(request);
            const n = r.readU32();
            const steps = [];
            for (let i = 0; i < n; i++) steps.push(decodeTimelineStepInputWire(r));
            const timeMs = r.readF32();
            r.requireEnd();
            const out = client.evaluateTimeline(steps, timeMs);
            w.putU32(out.length);
            for (const s of out) encodeMotionTrackSampleWire(w, s);
            return w.toBytes();
          }
          case MotionMethods.dragConfigure: {
            const r = new _nv.WireReader(request);
            const cfg = decodeDragConfigWire(r);
            const ix = r.readF32(), iy = r.readF32();
            r.requireEnd();
            client.dragConfigure(cfg, ix, iy);
            return new Uint8Array(0);
          }
          case MotionMethods.dragBegin: {
            encodeDragStateWire(w, client.dragBegin());
            return w.toBytes();
          }
          case MotionMethods.dragUpdate: {
            const r = new _nv.WireReader(request);
            const tx = r.readF32(), ty = r.readF32();
            r.requireEnd();
            encodeDragStateWire(w, client.dragUpdate(tx, ty));
            return w.toBytes();
          }
          case MotionMethods.dragRelease: {
            const r = new _nv.WireReader(request);
            const vx = r.readF32(), vy = r.readF32();
            r.requireEnd();
            encodeDragStateWire(w, client.dragRelease(vx, vy));
            return w.toBytes();
          }
          case MotionMethods.dragStep: {
            const r = new _nv.WireReader(request);
            const dt = r.readF32();
            r.requireEnd();
            encodeDragStateWire(w, client.dragStep(dt));
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown motion method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}

export { DragAxis, MotionPreference, StepPosition };
