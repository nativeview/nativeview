import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  GesturePhase,
  GesturesClient,
  GesturesMethods,
  PointerKind,
  PointerPhase,
  TreePriority,
  decodeGestureSpecNodeWire,
  decodePointerInputWire,
  encodeGestureStepResultWire,
  type GestureSpecNode,
} from '../../js/index.ts';

class LocalGesturesTransport implements NvServiceTransport {
  private _nextArena = 1n;
  private _nextTarget = 1;
  private _arenas = new Set<bigint>();

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== GesturesClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === GesturesMethods.createArena) {
      const r = new _nv.WireReader(request);
      r.readF32();
      r.readF32();
      r.requireEnd();
      const id = this._nextArena++;
      this._arenas.add(id);
      w.putU64(id);
      return w.toBytes();
    }
    if (methodId === GesturesMethods.destroyArena) {
      const r = new _nv.WireReader(request);
      const id = r.readU64();
      r.requireEnd();
      if (!this._arenas.delete(id)) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'closed');
      return new Uint8Array(0);
    }
    if (methodId === GesturesMethods.addTarget) {
      const r = new _nv.WireReader(request);
      const id = r.readU64();
      if (r.readBool()) r.readU32();
      r.readU32();
      decodeGestureSpecNodeWire(r);
      r.requireEnd();
      if (!this._arenas.has(id)) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'closed');
      w.putU32(this._nextTarget++);
      return w.toBytes();
    }
    if (methodId === GesturesMethods.onPointer) {
      const r = new _nv.WireReader(request);
      const id = r.readU64();
      const sample = decodePointerInputWire(r);
      r.requireEnd();
      if (!this._arenas.has(id)) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'closed');
      const outcomes =
        sample.phase === PointerPhase.Up && sample.hitTarget !== null
          ? [
              {
                tag: 'Tap' as const,
                target: sample.hitTarget,
                slot: 0,
                phase: GesturePhase.End,
                x: sample.x,
                y: sample.y,
                pointerCount: 1,
                timestampUs: sample.timestampUs,
                tapCount: 1,
                pointerKind: sample.pointerKind,
                button: sample.button,
              },
            ]
          : [];
      encodeGestureStepResultWire(w, {
        outcomes,
        nextDemand: { tag: 'Idle' },
        cancelledScroll: false,
        cancelledContextMenu: false,
        takenOverPointers: [],
      });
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
  _nv.NvServiceRegistry.setDefaultTransport(new LocalGesturesTransport());

  // #region quickstart
  const gestures = new GesturesClient();

  const arena = gestures.createArena(800, 600);
  try {
    const tap: GestureSpecNode = {
      tag: 'Tap',
      config: {
        count: 1,
        maxDurationMs: 0,
        maxDelayMs: 0,
        maxDistanceDp: 0,
        maxSpacingDp: 0,
        filter: { pointerKindsMask: 7, buttonMask: 1, minPointers: 1, maxPointers: 10 },
      },
      handleId: 0,
      relations: [],
    };
    const target = gestures.addTarget(arena, null, TreePriority.Default, tap);

    gestures.onPointer(arena, {
      pointerKind: PointerKind.Touch,
      pointerId: 1,
      phase: PointerPhase.Down,
      button: 0,
      buttons: 1,
      x: 120,
      y: 120,
      primary: true,
      modifiersMask: 0,
      timestampUs: 10_000n,
      hitTarget: target,
      scrollPending: false,
    });
    const up = gestures.onPointer(arena, {
      pointerKind: PointerKind.Touch,
      pointerId: 1,
      phase: PointerPhase.Up,
      button: 0,
      buttons: 0,
      x: 120,
      y: 120,
      primary: true,
      modifiersMask: 0,
      timestampUs: 40_000n,
      hitTarget: target,
      scrollPending: false,
    });

    const outcome = up.outcomes[0];
    if (!outcome || outcome.tag !== 'Tap' || outcome.phase !== GesturePhase.End) {
      throw new Error('expected Tap End outcome');
    }
    // #endregion quickstart
    console.log(`TypeScript GesturesClient example passed (target=${outcome.target})`);
  } finally {
    arena.close();
  }
}

main();
