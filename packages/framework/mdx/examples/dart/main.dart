import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_mdx_dart/ffi.dart';

final class _LocalMdxTransport implements NvServiceTransport {
  int _nextId = 1;
  final Map<int, String> _indexes = <int, String>{};

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final w = WireWriter();
    switch (methodId) {
      case MdxDirectConstants.methodCompileDocument:
        final r = WireReader(request);
        final route = r.readStr();
        final sourcePath = r.readStr();
        r.readStr();
        r.requireEnd();
        CompiledDocument(
          route: route,
          sourcePath: sourcePath,
          title: 'Intro',
          description: 'Build native docs.',
          frontmatter: const <KeyValue>[KeyValue(key: 'title', value: 'Intro')],
          toc: const <TocHeading>[TocHeading(level: 1, id: 'welcome', text: 'Welcome', line: 5)],
          blocks: const <Block>[
            BlockHeading(
              level: 1,
              id: 'welcome',
              content: <Inline>[InlineText('Welcome')],
              text: 'Welcome',
              line: 5,
            ),
          ],
          plainText: 'Welcome Build native docs.',
        ).encodeWire(w);
        return w.toBytes();
      case MdxDirectConstants.methodHighlightCode:
        final r = WireReader(request);
        r.readStr();
        final code = r.readStr();
        r.requireEnd();
        w.putU32(1);
        HighlightLine(
          lineNo: 1,
          highlighted: false,
          tokens: <HighlightSpan>[HighlightSpan(kind: MdxTokenKind.keyword, text: code)],
        ).encodeWire(w);
        return w.toBytes();
      case MdxDirectConstants.methodSearchBuild:
        final r = WireReader(request);
        final n = r.readU32();
        var route = '/intro';
        for (var i = 0; i < n; i++) {
          final d = SearchDocInput.decodeWire(r);
          if (i == 0) route = d.route;
        }
        r.requireEnd();
        final id = _nextId++;
        _indexes[id] = route;
        w.putU64(id);
        return w.toBytes();
      case MdxDirectConstants.methodSearchQuery:
        final r = WireReader(request);
        final id = r.readU64();
        r.readStr();
        r.readU32();
        r.requireEnd();
        final route = _indexes[id];
        if (route == null) throw DirectException(ModStatus.nullHandle.code, 'closed handle');
        w.putU32(1);
        SearchHit(
          route: route,
          title: 'Intro',
          section: 'Intro',
          anchor: '',
          excerpt: 'Build native docs.',
          score: 4.0,
        ).encodeWire(w);
        return w.toBytes();
      case MdxDirectConstants.methodSearchDestroy:
        final r = WireReader(request);
        final id = r.readU64();
        r.requireEnd();
        if (_indexes.remove(id) == null) {
          throw DirectException(ModStatus.nullHandle.code, 'closed handle');
        }
        return Uint8List(0);
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  NvServiceRegistry.setDefaultTransport(_LocalMdxTransport());
  // #region quickstart
  final mdx = MdxClient();

  const src = '---\ntitle: Intro\n---\n\n# Welcome\n\nBuild **native** docs.';
  final doc = mdx.compileDocument('/intro', 'intro.mdx', src);
  assert(doc.title == 'Intro' && doc.blocks.first is BlockHeading);

  final lines = mdx.highlightCode('rust', 'fn main() {}');
  assert(lines.length == 1);

  final index = mdx.searchBuild(const <SearchDocInput>[
    SearchDocInput(route: '/intro', sourcePath: 'intro.mdx', source: src),
  ]);
  try {
    final hits = mdx.searchQuery(index, 'native', 5);
    assert(hits.first.route == '/intro');
    // #endregion quickstart
    print('Dart MdxClient example passed: ${doc.title}');
  } finally {
    index.close();
  }
}
