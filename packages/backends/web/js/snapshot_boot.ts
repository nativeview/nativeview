// Instant localStorage snapshot paint before WASM boots.
// Compiled and minified at build time by `packages/backends/web/build.rs` (oxc).

export default (mountId: string, magic: string, staticSlug: string, staticVer: string): void => {
  try {
    const storage = localStorage;
    const doc = document;
    const mountEl = doc.getElementById(mountId);
    if (!mountEl) return;

    const params = new URL(location.href).searchParams;
    const getParam = (name: string): string | null => params.get(name);
    const slug = staticSlug || mountEl.dataset.nvApp;
    const schemaVer = staticVer || mountEl.dataset.nvSchema;
    const suffix = `:${slug}:v${schemaVer}`;
    const snapKey = `nv:snap${suffix}`;
    const stateKey = `nv:state${suffix}`;

    if (getParam("reset") === "1") {
      delete storage[snapKey];
      delete storage[stateKey];
      return;
    }

    const raw = storage[snapKey] as string | undefined;
    const headerEnd = raw ? raw.indexOf("\n") : -1;
    if (
      !slug ||
      !schemaVer ||
      !storage[stateKey] ||
      ["pair", "ssr", "sync", "wt"].some(getParam) ||
      headerEnd <= 0 ||
      !raw
    ) {
      return;
    }

    const [envelopeMagic, envelopeVer, , scrollSpec, ...lengths] = raw
      .slice(0, headerEnd)
      .split("|");
    let offset = headerEnd + 1;
    const [hashes, baseCss, ssrCss, markup] = lengths.map((len) => {
      const start = offset;
      offset += +len;
      return raw.slice(start, offset);
    });

    if (
      envelopeMagic !== magic ||
      envelopeVer !== schemaVer ||
      lengths.length !== 4 ||
      !markup ||
      offset !== raw.length
    ) {
      return;
    }

    const upsertStyle = (kind: string, css: string, hashAttr?: string): void => {
      const attr = `data-nv-${kind}`;
      const styleEl =
        doc.querySelector(`[${attr}]`) ?? doc.head.appendChild(doc.createElement("style"));
      styleEl.setAttribute(attr, "");
      if (hashAttr) (styleEl as HTMLElement).dataset.nvHashes = hashAttr;
      styleEl.textContent = css;
    };

    upsertStyle("base", baseCss);
    upsertStyle("ssr", ssrCss, hashes);
    mountEl.innerHTML = markup;
    mountEl.dataset.nvRestored = "1";

    if (scrollSpec) {
      const scrollers = mountEl.querySelectorAll(".nv-s");
      scrollSpec.replace(/(\d+):(\d+)/g, (_, indexStr: string, scrollTopStr: string) => {
        const scroller = scrollers[+indexStr];
        if (scroller) scroller.scrollTop = +scrollTopStr;
        return "";
      });
    }
  } catch {}
};
