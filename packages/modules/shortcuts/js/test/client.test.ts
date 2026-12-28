import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  NamedShortcutKey,
  PhysicalKeyCode,
  PlatformKeyStyle,
  ShortcutControlPolicy,
  ShortcutInputPolicy,
  ShortcutsClient,
  loadShortcutsWasm,
  type ShortcutInput,
  type ShortcutSpec,
} from '../index.ts';

function makeInput(partial: Partial<ShortcutInput> & { key: string }): ShortcutInput {
  return {
    key: partial.key,
    code: partial.code ?? '',
    ctrl: partial.ctrl ?? false,
    meta: partial.meta ?? false,
    shift: partial.shift ?? false,
    alt: partial.alt ?? false,
    repeat: partial.repeat ?? false,
    inTextInput: partial.inTextInput ?? false,
    inInteractiveControl: partial.inInteractiveControl ?? false,
    isComposing: partial.isComposing ?? false,
    keyCode: partial.keyCode ?? 0,
  };
}

test('ShortcutsClient.fromWasm + WasmServiceRouter execute live Rust DirectShortcutsEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_SHORTCUTS_WASM ||
    resolve(
      here,
      '../../../../../target/wasm32-unknown-unknown/debug/nativeview_shortcuts.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build shortcuts --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadShortcutsWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = ShortcutsClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      client.clear();
      const globalScope = client.pushScope(0, true, false);
      assert.ok(globalScope > 0);

      const cmdK: ShortcutSpec = {
        mods: 1, // PRIMARY
        trigger: { tag: 'Physical', value: PhysicalKeyCode.KeyK },
        inputPolicy: ShortcutInputPolicy.AllowInTextInput,
        controlPolicy: ShortcutControlPolicy.BlockOnInteractiveControl,
        preventDefault: true,
        allowRepeat: false,
      };
      const cmdKId = client.register(globalScope, cmdK);
      assert.equal(client.formatHint(cmdK, PlatformKeyStyle.Apple), '⌘K');
      assert.equal(client.formatHint(cmdK, PlatformKeyStyle.Standard), 'Ctrl+K');

      const helpQ: ShortcutSpec = {
        mods: 0,
        trigger: { tag: 'LogicalChar', value: '?'.codePointAt(0)! },
        inputPolicy: ShortcutInputPolicy.BlockInTextInput,
        controlPolicy: ShortcutControlPolicy.BlockOnInteractiveControl,
        preventDefault: true,
        allowRepeat: false,
      };
      const helpId = client.register(globalScope, helpQ);

      assert.equal(
        client.resolve(
          makeInput({ key: 'л', code: 'KeyK', meta: true, inTextInput: true }),
          PlatformKeyStyle.Apple,
        ),
        cmdKId,
      );
      assert.equal(
        client.resolve(
          makeInput({ key: '?', code: 'Slash', inTextInput: true }),
          PlatformKeyStyle.Standard,
        ),
        null,
      );
      assert.equal(
        client.resolve(
          makeInput({ key: '?', code: 'Slash' }),
          PlatformKeyStyle.Standard,
        ),
        helpId,
      );

      // Modal barrier + Named trigger
      const modalScope = client.pushScope(10, true, true);
      const escSpec: ShortcutSpec = {
        mods: 0,
        trigger: { tag: 'Named', value: NamedShortcutKey.Escape },
        inputPolicy: ShortcutInputPolicy.AllowInTextInput,
        controlPolicy: ShortcutControlPolicy.BlockOnInteractiveControl,
        preventDefault: true,
        allowRepeat: false,
      };
      const escId = client.register(modalScope, escSpec);
      assert.equal(
        client.resolve(makeInput({ key: 'k', code: 'KeyK', meta: true }), PlatformKeyStyle.Apple),
        null,
      );
      assert.equal(
        client.resolve(makeInput({ key: 'Escape', code: 'Escape' }), PlatformKeyStyle.Apple),
        escId,
      );
      assert.equal(client.setScopeActive(modalScope, false), true);
      assert.equal(
        client.resolve(makeInput({ key: 'k', code: 'KeyK', meta: true }), PlatformKeyStyle.Apple),
        cmdKId,
      );

      // Conflicts + validation + parsers
      const dupId = client.register(globalScope, cmdK);
      const conflicts = client.detectConflicts();
      assert.equal(conflicts.length, 1);
      assert.equal(conflicts[0].winnerBindingId, dupId);
      assert.equal(conflicts[0].shadowedBindingId, cmdKId);

      client.validatePortable(cmdK);
      assert.throws(() => {
        client.validatePortable({
          mods: 16, // ALT
          trigger: { tag: 'LogicalChar', value: 'a'.codePointAt(0)! },
          inputPolicy: ShortcutInputPolicy.BlockInTextInput,
          controlPolicy: ShortcutControlPolicy.BlockOnInteractiveControl,
          preventDefault: true,
          allowRepeat: false,
        });
      });
      assert.equal(client.parsePhysicalCode('KeyK'), PhysicalKeyCode.KeyK);
      assert.equal(client.parseNamedKey('Esc'), NamedShortcutKey.Escape);
      assert.equal(
        client.detectPlatformFromBrowser('MacIntel', 'Mozilla/5.0'),
        PlatformKeyStyle.Apple,
      );
      assert.throws(() => client.register(99999, cmdK));
      client.clear();
    }
  } finally {
    loaded.dispose();
  }
});
