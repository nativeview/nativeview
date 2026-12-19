import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  MdxClient,
  MdxMethods,
  MdxTokenKind,
  loadMdxWasm,
  type Block,
} from '../index.ts';

const SAMPLE_MDX = `---
title: Guide
order: 2
---

# Hello **World**

See [NativeView](https://nativeview.org) and \`code\`.

:::callout{kind="tip" title="Note"}
Nested **tip**.
:::

<Badge label="Beta" count={3} active={true} />

\`\`\`rust
fn main() {}
\`\`\`
`;

test('MdxClient.fromWasm + WasmServiceRouter execute live Rust DirectMdxEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_MDX_WASM ||
    resolve(
      here,
      '../../../../../target/wasm32-unknown-unknown/debug/nativeview_mdx.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build mdx --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadMdxWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = MdxClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      // 1. Recursive tagged-union AST compilation
      const doc = client.compileDocument('/guide', 'guide.mdx', SAMPLE_MDX);
      assert.equal(doc.route, '/guide');
      assert.equal(doc.title, 'Guide');
      assert.equal(doc.toc.length, 1);

      const first: Block | undefined = doc.blocks[0];
      assert.ok(first && first.tag === 'Heading' && first.level === 1);
      assert.ok(first.content.some((i) => i.tag === 'Strong'));

      const para = doc.blocks.find((b) => b.tag === 'Paragraph');
      assert.ok(para && para.tag === 'Paragraph');
      assert.ok(para.content.some((i) => i.tag === 'Link' && i.url === 'https://nativeview.org'));
      assert.ok(para.content.some((i) => i.tag === 'Code' && i.value === 'code'));

      const dir = doc.blocks.find((b) => b.tag === 'Directive');
      assert.ok(dir && dir.tag === 'Directive' && dir.value.tag === 'Callout');

      const comp = doc.blocks.find((b) => b.tag === 'Component');
      assert.ok(comp && comp.tag === 'Component' && comp.value.name === 'Badge');
      assert.ok(comp.value.props.some((p) => p.name === 'count' && p.value.tag === 'Integer' && p.value.value === 3n));
      assert.ok(comp.value.props.some((p) => p.name === 'active' && p.value.tag === 'Flag' && p.value.value === true));

      // 2. Frontmatter, URL safety, slugify, syntax highlight
      const fm = client.parseFrontmatter(SAMPLE_MDX);
      assert.ok(fm.some((kv) => kv.key === 'title' && kv.value === 'Guide'));
      assert.equal(client.isSafeUrl('https://nativeview.org'), true);
      assert.equal(client.isSafeUrl('javascript:alert(1)'), false);
      assert.equal(client.slugify('Hello, World!'), 'hello-world');

      const lines = client.highlightCode('rust', 'fn main() {}');
      assert.equal(lines.length, 1);
      assert.ok(lines[0]!.tokens.some((tok) => tok.kind === MdxTokenKind.Keyword && tok.text === 'fn'));

      // 3. Streaming parser handle lifecycle
      const stream = client.streamCreate({ closeUnclosedInlines: true, highlightStreamingCode: true });
      try {
        assert.equal(client.liveStreamCount(), 1);
        const u1 = client.streamPushChunk(stream, '# Stream\n\nHello **wor');
        assert.equal(u1.finished, false);
        assert.ok(u1.newCommitted.length > 0 || u1.tail.length > 0);
        const u2 = client.streamPushChunk(stream, 'ld**\n');
        assert.equal(u2.finished, false);
        const fin = client.streamFinish(stream);
        assert.equal(fin.finished, true);
      } finally {
        stream.close();
      }
      assert.equal(client.liveStreamCount(), 0);
      assert.throws(() => client.streamFinish(stream));

      // 4. Search index build, binary encode/decode, and query
      const built = client.searchBuild([
        { route: '/routing', sourcePath: 'routing.mdx', source: '# Routing\n\nNested stack navigation.' },
      ]);
      try {
        assert.equal(client.liveSearchCount(), 1);
        const bytes = client.searchEncode(built);
        assert.ok(bytes.length > 0);
        const decoded = client.searchDecode(bytes);
        try {
          const hits = client.searchQuery(decoded, 'navigation', 5);
          assert.equal(hits.length, 1);
          assert.equal(hits[0]!.route, '/routing');
        } finally {
          decoded.close();
        }
      } finally {
        built.close();
      }
      assert.equal(client.liveSearchCount(), 0);
    }

    assert.throws(() => {
      router.invokeSync(MdxClient.SERVICE_ID, MdxMethods.searchDecode, new Uint8Array([1, 2, 3]));
    });
  } finally {
    loaded.dispose();
  }
});
