// Node `--import` hook for in-repo consumers of `@nativeview/host` (the `packages/modules/*/js`
// packages and their generated `ts/` leaves): resolves `@nativeview/host[/<subpath>]` through this
// package's `@nativeview/source` export condition to its TypeScript sources, so their tests run on
// Node's type stripping with no install and no `dist/` build.
import { readFileSync } from 'node:fs';
import { registerHooks } from 'node:module';

const PKG = '@nativeview/host';
const { exports } = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier !== PKG && !specifier.startsWith(`${PKG}/`)) {
      return nextResolve(specifier, context);
    }
    const subpath = `.${specifier.slice(PKG.length)}`;
    const source = exports[subpath]?.['@nativeview/source'];
    if (!source) {
      throw new Error(`${specifier}: ${PKG} exports no '${subpath}' with an @nativeview/source condition`);
    }
    return { url: new URL(source, new URL('../', import.meta.url)).href, shortCircuit: true };
  },
});
