import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_mdx_dart/ffi.dart';
import 'package:test/test.dart';

const String _sampleMdx = '''
---
title: Guide
order: 2
---

# Hello **World**

See [NativeView](https://nativeview.org) and `code`.

:::callout{kind="tip" title="Note"}
Nested **tip**.
:::

<Badge label="Beta" count={3} active={true} />

```rust
fn main() {}
```
''';

String? _findRepoRoot() {
  final envRoot = Platform.environment['NV_REPO_ROOT'];
  if (envRoot != null && envRoot.isNotEmpty && File('$envRoot/Cargo.lock').existsSync()) {
    return envRoot;
  }
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) {
      return dir.path;
    }
  }
  return null;
}

String _dylibName(String stem) =>
    Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';

void _verifyClient(MdxClient client) {
  final doc = client.compileDocument('/guide', 'guide.mdx', _sampleMdx);
  expect(doc.route, '/guide');
  expect(doc.title, 'Guide');
  expect(doc.toc.length, 1);

  final first = doc.blocks.first;
  expect(first, isA<BlockHeading>());
  final heading = first as BlockHeading;
  expect(heading.level, 1);
  expect(heading.content.any((i) => i is InlineStrong), isTrue);

  final hasCallout = doc.blocks.any(
    (b) => b is BlockDirective && b.value is DirectiveBlockCallout,
  );
  expect(hasCallout, isTrue);

  final hasBadge = doc.blocks.any((b) {
    if (b is! BlockComponent || b.value.name != 'Badge') return false;
    return b.value.props.any(
      (p) => p.name == 'count' && p.value is PropValueInteger && (p.value as PropValueInteger).value == 3,
    );
  });
  expect(hasBadge, isTrue);

  final fm = client.parseFrontmatter(_sampleMdx);
  expect(fm.any((kv) => kv.key == 'title' && kv.value == 'Guide'), isTrue);
  expect(client.isSafeUrl('https://nativeview.org'), isTrue);
  expect(client.isSafeUrl('javascript:alert(1)'), isFalse);
  expect(client.slugify('Hello, World!'), 'hello-world');

  final lines = client.highlightCode('rust', 'fn main() {}');
  expect(lines.length, 1);
  expect(lines.first.tokens.any((t) => t.kind == MdxTokenKind.keyword && t.text == 'fn'), isTrue);

  final stream = client.streamCreate(
    const StreamOptions(closeUnclosedInlines: true, highlightStreamingCode: true),
  );
  try {
    expect(client.liveStreamCount(), 1);
    final upd = client.streamPushChunk(stream, '# Title\n\nStreaming **bold');
    expect(upd.finished, isFalse);
    final fin = client.streamFinish(stream);
    expect(fin.finished, isTrue);
  } finally {
    stream.close();
  }
  expect(client.liveStreamCount(), 0);
  expect(() => client.streamFinish(stream), throwsA(isA<DirectException>()));

  final idx = client.searchBuild(const <SearchDocInput>[
    SearchDocInput(
      route: '/routing',
      sourcePath: 'routing.mdx',
      source: '# Routing\n\nNested stack navigation.',
    ),
  ]);
  try {
    expect(client.liveSearchCount(), 1);
    final bytes = client.searchEncode(idx);
    final decoded = client.searchDecode(bytes);
    try {
      final hits = client.searchQuery(decoded, 'navigation', 5);
      expect(hits.length, 1);
      expect(hits.first.route, '/routing');
    } finally {
      decoded.close();
    }
  } finally {
    idx.close();
  }
  expect(client.liveSearchCount(), 0);
  expect(() => client.searchDecode(Uint8List.fromList(const <int>[1, 2, 3])), throwsA(isA<DirectException>()));
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_MDX_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_mdx')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'MdxClient executes live Rust DirectMdxEngine via NvRuntimeRouterTransport and direct FFI',
    () {
      final api = RuntimeApi.open(rtPath!);
      final mod = MdxModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final routedClient = MdxClient.transport(router);
      final directClient = MdxClient.resolve(mod.library);

      try {
        _verifyClient(routedClient);
        _verifyClient(directClient);
      } finally {
        directClient.dispose();
        router.dispose();
        mod.unregister();
        session.dispose();
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build mdx` to run live libnv_runtime MdxClient test',
  );
}
