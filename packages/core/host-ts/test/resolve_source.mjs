// Node `--import` / Bun `--preload` hook for in-repo consumers of `@nativeview/host` (the
// `packages/modules/*/js` packages and their generated `ts/` leaves): resolves
// `@nativeview/host[/<subpath>]` through this package's `@nativeview/source` export condition to
// its TypeScript sources, so tests and benchmarks run with no install and no `dist/` build.
import { readFileSync } from 'node:fs';
import * as nodeModule from 'node:module';
import { fileURLToPath } from 'node:url';

const PKG = '@nativeview/host';
const { exports } = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));

function resolveSubpath(specifier) {
  const subpath = `.${specifier.slice(PKG.length)}`;
  const source = exports[subpath]?.['@nativeview/source'];
  if (!source) {
    throw new Error(`${specifier}: ${PKG} exports no '${subpath}' with an @nativeview/source condition`);
  }
  return new URL(source, new URL('../', import.meta.url));
}

if (typeof globalThis.Bun !== 'undefined' && typeof globalThis.Bun.plugin === 'function') {
  globalThis.Bun.plugin({
    name: 'nativeview-host-source',
    setup(build) {
      build.onResolve({ filter: /^@nativeview\/host(\/.*)?$/ }, (args) => ({
        path: fileURLToPath(resolveSubpath(args.path)),
      }));
    },
  });
} else if (typeof nodeModule.registerHooks === 'function') {
  nodeModule.registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier !== PKG && !specifier.startsWith(`${PKG}/`)) {
        return nextResolve(specifier, context);
      }
      return { url: resolveSubpath(specifier).href, shortCircuit: true };
    },
  });
}
