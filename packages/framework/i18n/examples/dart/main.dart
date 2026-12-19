import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_i18n_dart/ffi.dart';

final class _LocalI18nTransport implements NvServiceTransport {
  int _nextId = 1;
  final Set<int> _translators = <int>{};

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final w = WireWriter();
    switch (methodId) {
      case I18nDirectConstants.methodCreateTranslator:
        final r = WireReader(request);
        r.readStr();
        r.readStr();
        r.requireEnd();
        final id = _nextId++;
        _translators.add(id);
        w.putU64(id);
        return w.toBytes();
      case I18nDirectConstants.methodDestroyTranslator:
        final r = WireReader(request);
        final id = r.readU64();
        r.requireEnd();
        if (!_translators.remove(id)) {
          throw DirectException(ModStatus.nullHandle.code, 'closed');
        }
        return Uint8List(0);
      case I18nDirectConstants.methodInsertMessages:
        final r = WireReader(request);
        final id = r.readU64();
        r.readStr();
        final n = r.readU32();
        for (var i = 0; i < n; i++) {
          MessageEntry.decodeWire(r);
        }
        r.requireEnd();
        if (!_translators.contains(id)) {
          throw DirectException(ModStatus.nullHandle.code, 'closed');
        }
        return Uint8List(0);
      case I18nDirectConstants.methodTranslate:
        final r = WireReader(request);
        final id = r.readU64();
        r.readStr();
        final n = r.readU32();
        var user = '';
        var count = 0;
        for (var i = 0; i < n; i++) {
          final arg = MessageArg.decodeWire(r);
          if (arg is MessageArgText && arg.name == 'user') user = arg.value;
          if (arg is MessageArgInteger && arg.name == 'count') count = arg.value;
        }
        r.requireEnd();
        if (!_translators.contains(id)) {
          throw DirectException(ModStatus.nullHandle.code, 'closed');
        }
        return Uint8List.fromList(utf8.encode('Hi $user, $count items'));
      case I18nDirectConstants.methodPluralCategoryInt:
        final r = WireReader(request);
        r.readStr();
        r.readU32();
        final v = r.readI64();
        r.requireEnd();
        w.putU32((v == 1 ? PluralCategory.one : PluralCategory.few).rawValue);
        return w.toBytes();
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
  NvServiceRegistry.setDefaultTransport(_LocalI18nTransport());
  // #region quickstart
  final i18n = I18nClient();

  final tr = i18n.createTranslator('en-US', 'en-US');
  try {
    i18n.insertMessages(tr, 'en-US', const <MessageEntry>[
      MessageEntry(
        key: 'items',
        template: 'Hi {user}, {count, plural, =0 {no items} one {# item} other {# items}}',
      ),
    ]);
    final text = i18n.translate(tr, 'items', const <MessageArg>[
      MessageArgText(name: 'user', value: 'Ada'),
      MessageArgInteger(name: 'count', value: 3),
    ]);
    assert(text == 'Hi Ada, 3 items');

    final plural = i18n.pluralCategoryInt('pl-PL', PluralKind.cardinal, 3);
    assert(plural == PluralCategory.few);
    // #endregion quickstart
    print('Dart I18nClient example passed: $text');
  } finally {
    tr.close();
  }
}
