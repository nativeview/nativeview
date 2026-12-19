import 'dart:io';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_i18n_dart/ffi.dart';
import 'package:test/test.dart';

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

void _verifyClient(I18nClient client) {
  final info = client.parseLocale('ar_EG');
  expect(info.canonicalTag, 'ar-EG');
  expect(info.direction, LocaleDirection.rtl);
  expect(info.isRtl, isTrue);

  expect(client.fallbackChain('zh-Hans-CN', 'en'), <String>['zh-Hans-CN', 'zh-Hans', 'zh', 'en']);
  expect(client.bestMatch('de-AT', const <String>['en-US', 'de-DE']), 'de-DE');
  expect(client.shouldMirrorIcon(LocaleDirection.rtl, IconMirrorPolicy.directional), isTrue);
  expect(client.shouldMirrorIcon(LocaleDirection.rtl, IconMirrorPolicy.fixed), isFalse);

  final tr = client.createTranslator('en-US', 'en-US');
  try {
    expect(client.liveTranslatorCount(), 1);
    client.insertMessages(tr, 'en-US', const <MessageEntry>[
      MessageEntry(
        key: 'items',
        template: 'Hi {user}, {count, plural, =0 {no items} one {# item} other {# items}} ({ratio})',
      ),
    ]);
    final out = client.translate(tr, 'items', const <MessageArg>[
      MessageArgText(name: 'user', value: 'Ada'),
      MessageArgInteger(name: 'count', value: 3),
      MessageArgFixedDecimal(name: 'ratio', value: 1.5, fractionDigits: 2),
    ]);
    expect(out, 'Hi Ada, 3 items (1.50)');

    expect(client.translate(tr, 'missing.key', const <MessageArg>[]), 'missing.key');
    final diags = client.takeMissingDiagnostics(tr);
    expect(diags.length, 1);
    expect(diags.first.key, 'missing.key');

    client.setPseudoLocalize(tr, true);
    final pseudo = client.translate(tr, 'items', const <MessageArg>[
      MessageArgText(name: 'user', value: 'Ada'),
      MessageArgInteger(name: 'count', value: 3),
      MessageArgFixedDecimal(name: 'ratio', value: 1.5, fractionDigits: 2),
    ]);
    expect(pseudo.startsWith('[') && pseudo.contains('Ada'), isTrue);
  } finally {
    tr.close();
  }
  expect(client.liveTranslatorCount(), 0);
  expect(() => client.setLocale(tr, 'en-US'), throwsA(isA<DirectException>()));

  const opts = NumberFormatOptions(
    style: NumberStyle.decimal,
    roundingMode: RoundingMode.halfAwayFromZero,
    minFractionDigits: 2,
    maxFractionDigits: 2,
    useGrouping: true,
  );
  expect(client.formatNumber('en-US', 1234.5, opts), '1,234.50');
  expect(client.formatCurrency('en-US', 12.5, 'USD'), contains('12.50'));
  expect(client.formatDate('en-US', const CalendarDate(year: 2026, month: 3, day: 15), DateStyle.short), isNotEmpty);
  expect(client.formatTime('de-DE', const CalendarTime(hour: 14, minute: 30, second: 5), TimeStyle.short), contains('14:30'));
  expect(client.formatRelativeTime('en-US', -2, RelativeUnit.hour), contains('2'));
  expect(client.pluralCategory('en-US', PluralKind.ordinal, 2.0), PluralCategory.two);
  expect(client.pluralCategoryInt('pl-PL', PluralKind.cardinal, 3), PluralCategory.few);
  expect(client.firstDayOfWeek('de-DE'), Weekday.monday);
  expect(client.localeMetadata('en-US').decimalSeparator, '.');
  expect(client.pseudoLocalize('Hello {name}'), contains('{name}'));
  expect(() => client.parseLocale(''), throwsA(isA<DirectException>()));
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_I18N_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_i18n')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'I18nClient executes live Rust DirectI18nEngine via NvRuntimeRouterTransport and direct FFI',
    () {
      final api = RuntimeApi.open(rtPath!);
      final mod = I18nModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final routedClient = I18nClient.transport(router);
      final directClient = I18nClient.resolve(mod.library);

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
        : 'run `cargo xtask module build i18n` to run live libnv_runtime I18nClient test',
  );
}
