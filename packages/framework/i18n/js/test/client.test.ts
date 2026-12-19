import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  DateStyle,
  I18nClient,
  I18nMethods,
  IconMirrorPolicy,
  LocaleDirection,
  NumberStyle,
  PluralCategory,
  PluralKind,
  RelativeUnit,
  RoundingMode,
  TimeStyle,
  Weekday,
  loadI18nWasm,
  type MessageArg,
} from '../index.ts';

test('I18nClient.fromWasm + WasmServiceRouter execute live Rust DirectI18nEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_I18N_WASM ||
    resolve(
      here,
      '../../../../../target/wasm32-unknown-unknown/debug/nativeview_i18n.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build i18n --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadI18nWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = I18nClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      const info = client.parseLocale('ar_EG');
      assert.equal(info.canonicalTag, 'ar-EG');
      assert.equal(info.direction, LocaleDirection.Rtl);
      assert.equal(info.isRtl, true);

      assert.deepEqual(client.fallbackChain('zh-Hans-CN', 'en'), ['zh-Hans-CN', 'zh-Hans', 'zh', 'en']);
      assert.equal(client.bestMatch('de-AT', ['en-US', 'de-DE']), 'de-DE');
      assert.equal(client.shouldMirrorIcon(LocaleDirection.Rtl, IconMirrorPolicy.Directional), true);
      assert.equal(client.shouldMirrorIcon(LocaleDirection.Rtl, IconMirrorPolicy.Fixed), false);

      const tr = client.createTranslator('en-US', 'en-US');
      try {
        assert.equal(client.liveTranslatorCount(), 1);
        client.insertMessages(tr, 'en-US', [
          {
            key: 'items',
            template: 'Hi {user}, {count, plural, =0 {no items} one {# item} other {# items}} ({ratio}, {exact})',
          },
        ]);
        const args: Array<MessageArg> = [
          { tag: 'Text', name: 'user', value: 'Ada' },
          { tag: 'Integer', name: 'count', value: 3n },
          { tag: 'FixedDecimal', name: 'ratio', value: 1.5, fractionDigits: 2 },
          { tag: 'DecimalText', name: 'exact', value: '2.50' },
        ];
        assert.equal(client.translate(tr, 'items', args), 'Hi Ada, 3 items (1.50, 2.50)');

        assert.equal(client.translate(tr, 'missing.key', []), 'missing.key');
        const diags = client.takeMissingDiagnostics(tr);
        assert.equal(diags.length, 1);
        assert.equal(diags[0]!.key, 'missing.key');

        client.setPseudoLocalize(tr, true);
        const pseudo = client.translate(tr, 'items', args);
        assert.ok(pseudo.startsWith('[') && pseudo.endsWith(']') && pseudo.includes('Ada'));
        client.setPseudoLocalize(tr, false);
        client.setLocale(tr, 'de-DE');
      } finally {
        tr.close();
      }
      assert.equal(client.liveTranslatorCount(), 0);
      assert.throws(() => client.setLocale(tr, 'en-US'));

      assert.equal(
        client.formatNumber('en-US', 1234.5, {
          style: NumberStyle.Decimal,
          roundingMode: RoundingMode.HalfAwayFromZero,
          minFractionDigits: 2,
          maxFractionDigits: 2,
          useGrouping: true,
        }),
        '1,234.50',
      );
      assert.ok(client.formatCurrency('en-US', 12.5, 'USD').includes('12.50'));
      assert.ok(client.formatDate('en-US', { year: 2026, month: 3, day: 15 }, DateStyle.Short).length > 0);
      assert.ok(client.formatTime('de-DE', { hour: 14, minute: 30, second: 5 }, TimeStyle.Short).includes('14:30'));
      assert.ok(client.formatRelativeTime('en-US', -2n, RelativeUnit.Hour).includes('2'));
      assert.equal(client.pluralCategory('en-US', PluralKind.Ordinal, 2), PluralCategory.Two);
      assert.equal(client.pluralCategoryInt('pl-PL', PluralKind.Cardinal, 3n), PluralCategory.Few);
      assert.equal(client.firstDayOfWeek('de-DE'), Weekday.Monday);
      assert.equal(client.localeMetadata('en-US').decimalSeparator, '.');
      const p = client.pseudoLocalize('Hello {name}');
      assert.ok(p.startsWith('[') && p.includes('{name}'));
    }

    assert.throws(() => {
      router.invokeSync(I18nClient.SERVICE_ID, I18nMethods.parseLocale, new Uint8Array(0));
    });
  } finally {
    loaded.dispose();
  }
});
