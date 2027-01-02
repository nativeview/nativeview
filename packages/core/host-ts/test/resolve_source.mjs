// Node `--import` / Bun `--preload` hook for in-repo consumers of `@nativeview/host` (the
// `packages/modules/*/js` packages and their generated `ts/` leaves): resolves
// `@nativeview/host[/<subpath>]` through this package's `@nativeview/source` export condition to
// its TypeScript sources, so tests and benchmarks run with no install and no `dist/` build. A
// relative import of a `.js` file that only exists as `.ts` (the generated clients, which TypeScript
// wants imported under the name they are compiled to) resolves to the source; Bun does that itself.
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
        try {
          return nextResolve(specifier, context);
        } catch (error) {
          if (error?.code !== 'ERR_MODULE_NOT_FOUND' || !/^\.{1,2}\/.*\.js$/.test(specifier)) throw error;
          return nextResolve(specifier.replace(/\.js$/, '.ts'), context);
        }
      }
      return { url: resolveSubpath(specifier).href, shortCircuit: true };
    },
  });
}
