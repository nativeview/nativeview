import * as _nv from '@nativeview/host';
import {
  I18nClient,
  I18nMethods,
  TranslatorHandle,
  decodeCalendarDateWire,
  decodeCalendarTimeWire,
  decodeDateStyleWire,
  decodeIconMirrorPolicyWire,
  decodeLocaleDirectionWire,
  decodeMessageArgWire,
  decodeMessageEntryWire,
  decodeNumberFormatOptionsWire,
  decodePluralKindWire,
  decodeRelativeUnitWire,
  decodeTimeStyleWire,
  encodeLocaleInfoWire,
  encodeLocaleMetadataWire,
  encodeMissingKeyDiagnosticWire,
  type I18nDirectWasmExports,
  type MessageArg,
  type MessageEntry,
} from './i18n_hybrid.generated.ts';

export * from './i18n_hybrid.generated.ts';

export interface LoadedI18nModule {
  readonly client: I18nClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

function readTranslatorHandle(r: _nv.WireReader): TranslatorHandle {
  const id = r.readU64();
  if (id === 0n) throw new _nv.WireCodecError('invalidHandle', 'zero TranslatorHandle on wire');
  return new TranslatorHandle(id);
}

/**
 * Loads the standalone `nativeview_i18n.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and optionally registers `I18nClient.SERVICE_ID` on a shared `WasmServiceRouter`.
 */
export async function loadI18nWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedI18nModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as I18nDirectWasmExports;
  const client = I18nClient.fromWasm(exports, host);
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
    unregister = router.register(I18nClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case I18nMethods.parseLocale: {
            const tag = _nv.decodeUtf8Strict(request);
            const w = new _nv.WireWriter();
            encodeLocaleInfoWire(w, client.parseLocale(tag));
            return w.toBytes();
          }
          case I18nMethods.fallbackChain: {
            const r = new _nv.WireReader(request);
            const tag = r.readStr();
            const defTag = r.readBool() ? r.readStr() : null;
            r.requireEnd();
            const out = client.fallbackChain(tag, defTag);
            const w = new _nv.WireWriter();
            w.putU32(out.length);
            for (const s of out) w.putStr(s);
            return w.toBytes();
          }
          case I18nMethods.bestMatch: {
            const r = new _nv.WireReader(request);
            const req = r.readStr();
            const n = r.readU32();
            if (n > _nv.MAX_WIRE_VEC_ITEMS) throw new _nv.WireCodecError('lenOverflow', String(n));
            const avail: Array<string> = [];
            for (let i = 0; i < n; i++) avail.push(r.readStr());
            r.requireEnd();
            return _nv.encodeOptRawStr(client.bestMatch(req, avail));
          }
          case I18nMethods.shouldMirrorIcon: {
            const r = new _nv.WireReader(request);
            const dir = decodeLocaleDirectionWire(r);
            const policy = decodeIconMirrorPolicyWire(r);
            r.requireEnd();
            const w = new _nv.WireWriter();
            w.putBool(client.shouldMirrorIcon(dir, policy));
            return w.toBytes();
          }
          case I18nMethods.createTranslator: {
            const r = new _nv.WireReader(request);
            const defLoc = r.readStr();
            const actLoc = r.readStr();
            r.requireEnd();
            const h = client.createTranslator(defLoc, actLoc);
            const w = new _nv.WireWriter();
            w.putU64(h.takeRawValue());
            return w.toBytes();
          }
          case I18nMethods.destroyTranslator: {
            const r = new _nv.WireReader(request);
            const h = readTranslatorHandle(r);
            r.requireEnd();
            client.destroyTranslator(h);
            return new Uint8Array(0);
          }
          case I18nMethods.liveTranslatorCount: {
            if (request.length !== 0) throw new _nv.DirectError(_nv.ModStatus.Codec, 'unexpected args');
            const w = new _nv.WireWriter();
            w.putU32(client.liveTranslatorCount());
            return w.toBytes();
          }
          case I18nMethods.insertMessages: {
            const r = new _nv.WireReader(request);
            const h = readTranslatorHandle(r);
            const loc = r.readStr();
            const n = r.readU32();
            if (n > _nv.MAX_WIRE_VEC_ITEMS) throw new _nv.WireCodecError('lenOverflow', String(n));
            const entries: Array<MessageEntry> = [];
            for (let i = 0; i < n; i++) entries.push(decodeMessageEntryWire(r));
            r.requireEnd();
            client.insertMessages(h, loc, entries);
            return new Uint8Array(0);
          }
          case I18nMethods.setLocale: {
            const r = new _nv.WireReader(request);
            const h = readTranslatorHandle(r);
            const loc = r.readStr();
            r.requireEnd();
            client.setLocale(h, loc);
            return new Uint8Array(0);
          }
          case I18nMethods.setPseudoLocalize: {
            const r = new _nv.WireReader(request);
            const h = readTranslatorHandle(r);
            const enabled = r.readBool();
            r.requireEnd();
            client.setPseudoLocalize(h, enabled);
            return new Uint8Array(0);
          }
          case I18nMethods.translate: {
            const r = new _nv.WireReader(request);
            const h = readTranslatorHandle(r);
            const key = r.readStr();
            const n = r.readU32();
            if (n > _nv.MAX_WIRE_VEC_ITEMS) throw new _nv.WireCodecError('lenOverflow', String(n));
            const args: Array<MessageArg> = [];
            for (let i = 0; i < n; i++) args.push(decodeMessageArgWire(r));
            r.requireEnd();
            return _nv.encodeUtf8Strict(client.translate(h, key, args));
          }
          case I18nMethods.takeMissingDiagnostics: {
            const r = new _nv.WireReader(request);
            const h = readTranslatorHandle(r);
            r.requireEnd();
            const out = client.takeMissingDiagnostics(h);
            const w = new _nv.WireWriter();
            w.putU32(out.length);
            for (const d of out) encodeMissingKeyDiagnosticWire(w, d);
            return w.toBytes();
          }
          case I18nMethods.formatNumber: {
            const r = new _nv.WireReader(request);
            const loc = r.readStr();
            const value = r.readF64();
            const opts = decodeNumberFormatOptionsWire(r);
            r.requireEnd();
            return _nv.encodeUtf8Strict(client.formatNumber(loc, value, opts));
          }
          case I18nMethods.formatCurrency: {
            const r = new _nv.WireReader(request);
            const loc = r.readStr();
            const amount = r.readF64();
            const currency = r.readStr();
            r.requireEnd();
            return _nv.encodeUtf8Strict(client.formatCurrency(loc, amount, currency));
          }
          case I18nMethods.formatDate: {
            const r = new _nv.WireReader(request);
            const loc = r.readStr();
            const date = decodeCalendarDateWire(r);
            const style = decodeDateStyleWire(r);
            r.requireEnd();
            return _nv.encodeUtf8Strict(client.formatDate(loc, date, style));
          }
          case I18nMethods.formatTime: {
            const r = new _nv.WireReader(request);
            const loc = r.readStr();
            const time = decodeCalendarTimeWire(r);
            const style = decodeTimeStyleWire(r);
            r.requireEnd();
            return _nv.encodeUtf8Strict(client.formatTime(loc, time, style));
          }
          case I18nMethods.formatRelativeTime: {
            const r = new _nv.WireReader(request);
            const loc = r.readStr();
            const value = r.readI64();
            const unit = decodeRelativeUnitWire(r);
            r.requireEnd();
            return _nv.encodeUtf8Strict(client.formatRelativeTime(loc, value, unit));
          }
          case I18nMethods.pluralCategory: {
            const r = new _nv.WireReader(request);
            const loc = r.readStr();
            const kind = decodePluralKindWire(r);
            const value = r.readF64();
            r.requireEnd();
            const w = new _nv.WireWriter();
            w.putU32(client.pluralCategory(loc, kind, value));
            return w.toBytes();
          }
          case I18nMethods.pluralCategoryInt: {
            const r = new _nv.WireReader(request);
            const loc = r.readStr();
            const kind = decodePluralKindWire(r);
            const value = r.readI64();
            r.requireEnd();
            const w = new _nv.WireWriter();
            w.putU32(client.pluralCategoryInt(loc, kind, value));
            return w.toBytes();
          }
          case I18nMethods.firstDayOfWeek: {
            const loc = _nv.decodeUtf8Strict(request);
            const w = new _nv.WireWriter();
            w.putU32(client.firstDayOfWeek(loc));
            return w.toBytes();
          }
          case I18nMethods.localeMetadata: {
            const loc = _nv.decodeUtf8Strict(request);
            const w = new _nv.WireWriter();
            encodeLocaleMetadataWire(w, client.localeMetadata(loc));
            return w.toBytes();
          }
          case I18nMethods.pseudoLocalize: {
            const input = _nv.decodeUtf8Strict(request);
            return _nv.encodeUtf8Strict(client.pseudoLocalize(input));
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown i18n method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
