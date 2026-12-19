import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  MotionClient,
  MotionMethods,
  decodeEasingCurveWire,
  decodeRubberBandSpecWire,
  decodeStaggerFromWire,
  encodeSpringSpecWire,
} from '../../js/index.ts';

class LocalMotionTransport implements NvServiceTransport {
  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== MotionClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === MotionMethods.springFromDurationBounce) {
      encodeSpringSpecWire(w, {
        stiffness: 157.91, damping: 18.85, mass: 1.0, restDisplacement: 0.01, restVelocity: 0.01,
      });
      return w.toBytes();
    }
    if (methodId === MotionMethods.evalEasing) {
      const r = new _nv.WireReader(request);
      decodeEasingCurveWire(r);
      const t = r.readF32();
      r.requireEnd();
      w.putF32(t);
      return w.toBytes();
    }
    if (methodId === MotionMethods.computeStagger) {
      const r = new _nv.WireReader(request);
      const count = r.readU32(), delay = r.readU32(), start = r.readU32();
      decodeStaggerFromWire(r);
      r.requireEnd();
      const origin = count > 0 ? (count - 1) / 2 : 0;
      w.putU32(count);
      for (let i = 0; i < count; i++) {
        w.putU32(start + Math.round(Math.abs(i - origin) * delay));
      }
      return w.toBytes();
    }
    if (methodId === MotionMethods.evalRubberBand) {
      const r = new _nv.WireReader(request);
      const rb = decodeRubberBandSpecWire(r);
      const raw = r.readF32(), vp = r.readF32();
      r.requireEnd();
      const d = Math.max(vp, rb.minViewport);
      const cAbs = rb.c * Math.abs(raw);
      const mag = (cAbs * d) / (d + cAbs);
      w.putF32(raw < 0 ? -mag : mag);
      return w.toBytes();
    }
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

function main(): void {
  _nv.NvServiceRegistry.setDefaultTransport(new LocalMotionTransport());
  // #region quickstart
  const motion = new MotionClient();

  const spring = motion.springFromDurationBounce(0.5, 0.25);
  if (spring.stiffness <= 0) throw new Error('expected positive stiffness');

  const eased = motion.evalEasing({ tag: 'EaseInOut' }, 0.5);
  if (Math.abs(eased - 0.5) > 1e-3) throw new Error('expected midpoint 0.5');

  const delays = motion.computeStagger(5, 40, 0, { tag: 'Center' });
  if (delays.length !== 5 || delays[0] !== 80 || delays[2] !== 0) {
    throw new Error('unexpected centered stagger');
  }

  const resisted = motion.evalRubberBand({ c: 0.55, minViewport: 200 }, 100, 400);
  if (resisted <= 0 || resisted >= 100) throw new Error('expected bounded resistance');
  // #endregion quickstart
  console.log(`TypeScript MotionClient example passed: resisted=${resisted}`);
}

main();
