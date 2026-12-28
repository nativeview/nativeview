import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  PhysicalKeyCode,
  PlatformKeyStyle,
  ShortcutControlPolicy,
  ShortcutInputPolicy,
  ShortcutsClient,
  ShortcutsMethods,
  decodePlatformKeyStyleWire,
  decodeShortcutInputWire,
  decodeShortcutSpecWire,
  type ShortcutInput,
  type ShortcutSpec,
} from '../../js/index.ts';

class LocalShortcutsTransport implements NvServiceTransport {
  private nextScope = 0;
  private nextBinding = 0;
  private bindings: Array<[number, ShortcutSpec]> = [];

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== ShortcutsClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === ShortcutsMethods.pushScope) {
      const r = new _nv.WireReader(request);
      r.readI32(); r.readBool(); r.readBool(); r.requireEnd();
      w.putU32(++this.nextScope);
      return w.toBytes();
    }
    if (methodId === ShortcutsMethods.register) {
      const r = new _nv.WireReader(request);
      r.readU32();
      const spec = decodeShortcutSpecWire(r);
      r.requireEnd();
      const id = ++this.nextBinding;
      this.bindings.push([id, spec]);
      w.putU32(id);
      return w.toBytes();
    }
    if (methodId === ShortcutsMethods.formatHint) {
      const r = new _nv.WireReader(request);
      decodeShortcutSpecWire(r);
      const plat = decodePlatformKeyStyleWire(r);
      r.requireEnd();
      return new TextEncoder().encode(plat === PlatformKeyStyle.Apple ? '⌘K' : 'Ctrl+K');
    }
    if (methodId === ShortcutsMethods.resolve) {
      const r = new _nv.WireReader(request);
      const inp = decodeShortcutInputWire(r);
      r.readU32(); r.requireEnd();
      let hit: number | null = null;
      for (const [id, spec] of this.bindings) {
        if (
          spec.trigger.tag === 'Physical' &&
          spec.trigger.value === PhysicalKeyCode.KeyK &&
          inp.code === 'KeyK' &&
          inp.meta
        ) {
          hit = id;
        }
      }
      if (hit === null) {
        w.putBool(false);
      } else {
        w.putBool(true);
        w.putU32(hit);
      }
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
  _nv.NvServiceRegistry.setDefaultTransport(new LocalShortcutsTransport());
  // #region quickstart
  const shortcuts = new ShortcutsClient();

  const scope = shortcuts.pushScope(0, true, false);
  const cmdK: ShortcutSpec = {
    mods: 1, // PRIMARY
    trigger: { tag: 'Physical', value: PhysicalKeyCode.KeyK },
    inputPolicy: ShortcutInputPolicy.AllowInTextInput,
    controlPolicy: ShortcutControlPolicy.BlockOnInteractiveControl,
    preventDefault: true,
    allowRepeat: false,
  };
  const bindingId = shortcuts.register(scope, cmdK);

  const hint = shortcuts.formatHint(cmdK, PlatformKeyStyle.Apple);
  if (hint !== '⌘K') {
    throw new Error(`expected ⌘K, got ${hint}`);
  }

  const input: ShortcutInput = {
    key: 'k',
    code: 'KeyK',
    ctrl: false,
    meta: true,
    shift: false,
    alt: false,
    repeat: false,
    inTextInput: true,
    inInteractiveControl: false,
    isComposing: false,
    keyCode: 0,
  };
  const matched = shortcuts.resolve(input, PlatformKeyStyle.Apple);
  if (matched !== bindingId) {
    throw new Error('expected bindingId match');
  }
  // #endregion quickstart
  console.log(`TypeScript ShortcutsClient example passed: ${hint}`);
}

main();
