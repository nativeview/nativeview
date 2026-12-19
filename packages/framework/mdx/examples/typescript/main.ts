import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  MdxClient,
  MdxMethods,
  MdxTokenKind,
  decodeSearchDocInputWire,
  encodeCompiledDocumentWire,
  encodeHighlightLineWire,
  encodeSearchHitWire,
} from '../../js/index.ts';

class LocalMdxTransport implements NvServiceTransport {
  private _nextId = 1n;
  private _indexes = new Map<bigint, string>();

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== MdxClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === MdxMethods.compileDocument) {
      const r = new _nv.WireReader(request);
      const route = r.readStr();
      const sourcePath = r.readStr();
      r.readStr();
      r.requireEnd();
      encodeCompiledDocumentWire(w, {
        route,
        sourcePath,
        title: 'Intro',
        description: 'Build native docs.',
        frontmatter: [{ key: 'title', value: 'Intro' }],
        toc: [{ level: 1, id: 'welcome', text: 'Welcome', line: 5 }],
        blocks: [
          {
            tag: 'Heading',
            level: 1,
            id: 'welcome',
            content: [{ tag: 'Text', value: 'Welcome' }],
            text: 'Welcome',
            line: 5,
          },
        ],
        plainText: 'Welcome Build native docs.',
      });
      return w.toBytes();
    }
    if (methodId === MdxMethods.highlightCode) {
      const r = new _nv.WireReader(request);
      r.readStr();
      const code = r.readStr();
      r.requireEnd();
      w.putU32(1);
      encodeHighlightLineWire(w, {
        lineNo: 1,
        highlighted: false,
        tokens: [{ kind: MdxTokenKind.Keyword, text: code }],
      });
      return w.toBytes();
    }
    if (methodId === MdxMethods.searchBuild) {
      const r = new _nv.WireReader(request);
      const n = r.readU32();
      let route = '/intro';
      for (let i = 0; i < n; i++) {
        const d = decodeSearchDocInputWire(r);
        if (i === 0) route = d.route;
      }
      r.requireEnd();
      const id = this._nextId++;
      this._indexes.set(id, route);
      w.putU64(id);
      return w.toBytes();
    }
    if (methodId === MdxMethods.searchQuery) {
      const r = new _nv.WireReader(request);
      const id = r.readU64();
      r.readStr();
      r.readU32();
      r.requireEnd();
      const route = this._indexes.get(id);
      if (!route) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'closed handle');
      w.putU32(1);
      encodeSearchHitWire(w, {
        route,
        title: 'Intro',
        section: 'Intro',
        anchor: '',
        excerpt: 'Build native docs.',
        score: 4.0,
      });
      return w.toBytes();
    }
    if (methodId === MdxMethods.searchDestroy) {
      const r = new _nv.WireReader(request);
      const id = r.readU64();
      r.requireEnd();
      if (!this._indexes.delete(id)) {
        throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'closed handle');
      }
      return new Uint8Array(0);
    }
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

function main(): void {
  _nv.NvServiceRegistry.setDefaultTransport(new LocalMdxTransport());
  // #region quickstart
  const mdx = new MdxClient();

  const src = '---\ntitle: Intro\n---\n\n# Welcome\n\nBuild **native** docs.';
  const doc = mdx.compileDocument('/intro', 'intro.mdx', src);
  if (doc.title !== 'Intro' || doc.blocks[0]?.tag !== 'Heading') {
    throw new Error('expected compiled Intro heading');
  }

  const lines = mdx.highlightCode('rust', 'fn main() {}');
  if (lines.length !== 1) throw new Error('expected 1 highlighted line');

  const index = mdx.searchBuild([{ route: '/intro', sourcePath: 'intro.mdx', source: src }]);
  try {
    const hits = mdx.searchQuery(index, 'native', 5);
    if (hits[0]?.route !== '/intro') throw new Error('expected /intro search hit');
    // #endregion quickstart
    console.log(`TypeScript MdxClient example passed: ${doc.title}`);
  } finally {
    index.close();
  }
}

main();
