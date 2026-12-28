// @ts-check
/** @typedef {import('../ts/fonts_hybrid.generated.js').FontStyle} FontStyle */
/** @typedef {import('../ts/fonts_hybrid.generated.js').RegisteredFont} RegisteredFont */

const INVALID_FAMILY_RE = /[\u0000-\u001F\u007F"'\\{};<>]/;
const CONTROL_CHAR_RE = /[\u0000-\u001F\u007F]/;

/** @type {import('../ts/fonts_hybrid.generated.js').CreateFontsHost} */
export const createFontsHost = (_, rt) => {
  const g = /** @type {any} */ (globalThis);
  const FontFaceCtor = g.FontFace;
  const fontSet = g.document?.fonts;
  const supported = !!(FontFaceCtor && fontSet && typeof fontSet.add === 'function');
  /** @type {Map<number, { info: RegisteredFont, face: any }>} */
  const entries = new Map();
  let nextHandle = 1;

  /** @param {unknown} raw @returns {number} */
  function parseWeight(raw) {
    const n = Number.parseInt(String(raw ?? '400'), 10);
    return Number.isFinite(n) && n >= 1 && n <= 1000 ? n : 400;
  }

  /** @param {unknown} raw @returns {FontStyle} */
  function parseStyle(raw) {
    const s = String(raw ?? 'normal').toLowerCase();
    return /** @type {FontStyle} */ (s.startsWith('italic') ? 1 : s.startsWith('oblique') ? 2 : 0);
  }

  /** @param {string} family @param {string | ArrayBufferLike} source @returns {Promise<RegisteredFont>} */
  async function addFace(family, source) {
    if (!supported) throw rt.fail(rt.Unsupported, 'CSS Font Loading API unavailable');
    const trimmed = family.trim();
    if (!trimmed || INVALID_FAMILY_RE.test(trimmed)) {
      throw rt.fail(rt.InvalidArg, 'invalid CSS font-family name');
    }
    /** @type {any} */ let face;
    try {
      face = new FontFaceCtor(trimmed, source);
      const loaded = await face.load();
      fontSet.add(loaded);
      face = loaded;
    } catch (err) {
      const msg = err instanceof Error ? err.message : 'failed to load FontFace';
      throw rt.fail(rt.Codec, msg);
    }
    const handle = nextHandle++;
    /** @type {RegisteredFont} */
    const info = {
      handle,
      family: trimmed,
      weight: parseWeight(face.weight),
      style: parseStyle(face.style),
      isVariable: typeof face.weight === 'string' && face.weight.includes(' '),
    };
    entries.set(handle, { info, face });
    return info;
  }

  return {
    capabilities: () => ({
      registerBytes: supported,
      registerFile: supported,
      unregister: supported && typeof fontSet?.delete === 'function',
      systemFamilies: !!fontSet,
    }),
    registerBytes(family, data) {
      const bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
      if (bytes.byteLength < 12) throw rt.fail(rt.Codec, 'font payload too small');
      const slice = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
      return addFace(family, slice);
    },
    registerFile(family, path) {
      const trimmed = path.trim();
      if (!trimmed || CONTROL_CHAR_RE.test(trimmed)) throw rt.fail(rt.InvalidArg, 'invalid font URL');
      const escaped = trimmed.replaceAll('\\', '\\\\').replaceAll('"', '\\"').replaceAll(')', '\\)');
      return addFace(family, `url("${escaped}")`);
    },
    unregister(handle) {
      const victim = entries.get(handle);
      if (!victim) throw rt.fail(rt.NotFound, 'font handle not found');
      entries.delete(handle);
      fontSet?.delete?.(victim.face);
    },
    listRegistered: () => [...entries.values()].map((e) => e.info),
    listSystemFamilies() {
      if (!fontSet) throw rt.fail(rt.Unsupported, 'document.fonts unavailable');
      /** @type {Set<string>} */
      const names = new Set();
      for (const face of fontSet) {
        if (face?.family) names.add(String(face.family).replace(/^['"]|['"]$/g, ''));
      }
      return [...names].sort();
    },
    dispose() {
      for (const e of entries.values()) fontSet?.delete?.(e.face);
      entries.clear();
    },
  };
};
