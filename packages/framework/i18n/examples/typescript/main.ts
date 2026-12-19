import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  I18nClient,
  I18nMethods,
  PluralCategory,
  PluralKind,
  decodeMessageArgWire,
  decodeMessageEntryWire,
} from '../../js/index.ts';

class LocalI18nTransport implements NvServiceTransport {
  private _nextId = 1n;
  private _translators = new Set<bigint>();

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== I18nClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === I18nMethods.createTranslator) {
      const r = new _nv.WireReader(request);
      r.readStr();
      r.readStr();
      r.requireEnd();
      const id = this._nextId++;
      this._translators.add(id);
      w.putU64(id);
      return w.toBytes();
    }
    if (methodId === I18nMethods.destroyTranslator) {
      const r = new _nv.WireReader(request);
      const id = r.readU64();
      r.requireEnd();
      if (!this._translators.delete(id)) {
        throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'closed');
      }
      return new Uint8Array(0);
    }
    if (methodId === I18nMethods.insertMessages) {
      const r = new _nv.WireReader(request);
      const id = r.readU64();
      r.readStr();
      const n = r.readU32();
      for (let i = 0; i < n; i++) decodeMessageEntryWire(r);
      r.requireEnd();
      if (!this._translators.has(id)) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'closed');
      return new Uint8Array(0);
    }
    if (methodId === I18nMethods.translate) {
      const r = new _nv.WireReader(request);
      const id = r.readU64();
      r.readStr();
      const n = r.readU32();
      let user = '';
      let count = 0n;
      for (let i = 0; i < n; i++) {
        const arg = decodeMessageArgWire(r);
        if (arg.tag === 'Text' && arg.name === 'user') user = arg.value;
        if (arg.tag === 'Integer' && arg.name === 'count') count = arg.value;
      }
      r.requireEnd();
      if (!this._translators.has(id)) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'closed');
      return _nv.encodeUtf8Strict(`Hi ${user}, ${count} items`);
    }
    if (methodId === I18nMethods.pluralCategoryInt) {
      const r = new _nv.WireReader(request);
      r.readStr();
      r.readU32();
      const v = r.readI64();
      r.requireEnd();
      w.putU32(v === 1n ? PluralCategory.One : PluralCategory.Few);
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
  _nv.NvServiceRegistry.setDefaultTransport(new LocalI18nTransport());
  // #region quickstart
  const i18n = new I18nClient();

  const tr = i18n.createTranslator('en-US', 'en-US');
  try {
    i18n.insertMessages(tr, 'en-US', [
      {
        key: 'items',
        template: 'Hi {user}, {count, plural, =0 {no items} one {# item} other {# items}}',
      },
    ]);
    const text = i18n.translate(tr, 'items', [
      { tag: 'Text', name: 'user', value: 'Ada' },
      { tag: 'Integer', name: 'count', value: 3n },
    ]);
    if (text !== 'Hi Ada, 3 items') throw new Error(`unexpected translation: ${text}`);

    const plural = i18n.pluralCategoryInt('pl-PL', PluralKind.Cardinal, 3n);
    if (plural !== PluralCategory.Few) throw new Error('expected Few plural category');
    // #endregion quickstart
    console.log(`TypeScript I18nClient example passed: ${text}`);
  } finally {
    tr.close();
  }
}

main();
