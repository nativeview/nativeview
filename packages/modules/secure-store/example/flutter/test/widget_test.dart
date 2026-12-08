import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'package:nativeview_secure_store_showcase/src/controller.dart';
import 'package:nativeview_secure_store_showcase/src/screen.dart';

Future<void> tapVisible(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pump();
}

void main() {
  testWidgets('stores, reads, reveals, and deletes UTF-8 and binary secrets', (
    tester,
  ) async {
    final controller = VaultShowcaseController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(SecureStoreShowcaseApp(controller: controller));

    expect(find.text('<not found>'), findsOneWidget);

    await tapVisible(tester, find.text('Set UTF-8 Secret'));
    expect(controller.memoryEntryCount, 1);

    await tapVisible(tester, find.text('Get Secret'));
    expect(controller.formattedReadValue, contains('•'));

    await tapVisible(tester, find.byKey(const Key('reveal-switch')));
    expect(find.text('nv_demo_token_2026'), findsWidgets);

    await tapVisible(tester, find.text('Set Binary Sample (with 0x00)'));
    await tapVisible(tester, find.text('Get Secret'));
    expect(find.text('hex: 00 01 7F 80 FE FF 42'), findsOneWidget);

    await tapVisible(tester, find.text('Delete Secret'));
    expect(controller.memoryEntryCount, 0);
    expect(find.text('<not found>'), findsOneWidget);
  });

  testWidgets('reports ModStatus.unsupported honestly with no plaintext fallback',
      (tester) async {
    final controller = VaultShowcaseController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(SecureStoreShowcaseApp(controller: controller));

    await tester.tap(find.text('Unbound (Unsupported)'));
    await tester.pump();

    await tester.tap(find.text('Set UTF-8 Secret'));
    await tester.pump();
    expect(controller.lastError, contains('${ModStatus.unsupported.code}'));
  });

  testWidgets('rejects empty and NUL-containing service/account probes', (
    tester,
  ) async {
    final controller = VaultShowcaseController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(SecureStoreShowcaseApp(controller: controller));

    for (final label in <String>[
      'Empty Service',
      'Empty Account',
      'NUL in Service',
      'NUL in Account',
    ]) {
      await tester.ensureVisible(find.text(label));
      await tester.tap(find.text(label));
      await tester.pump();
      expect(
        controller.lastError,
        contains('${ModStatus.invalidArg.code}'),
        reason: 'probe $label must report ModStatus.invalidArg',
      );
    }
  });
}
