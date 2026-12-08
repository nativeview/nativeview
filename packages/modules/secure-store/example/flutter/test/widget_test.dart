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

  testWidgets('reports ModStatus.unsupported honestly, clears stale readout, and hides Entries chip',
      (tester) async {
    final controller = VaultShowcaseController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(SecureStoreShowcaseApp(controller: controller));
    expect(find.byKey(const Key('entries-count-chip')), findsOneWidget);

    await tapVisible(tester, find.text('Set UTF-8 Secret'));
    await tapVisible(tester, find.text('Get Secret'));
    expect(controller.lastReadBytes, isNotNull);

    await tapVisible(tester, find.text('Unbound (Unsupported)'));
    expect(controller.lastReadBytes, isNull);
    expect(find.text('<not found>'), findsOneWidget);
    expect(find.byKey(const Key('entries-count-chip')), findsNothing);

    await tapVisible(tester, find.text('Set UTF-8 Secret'));
    expect(controller.lastError, contains('${ModStatus.unsupported.code}'));
  });

  testWidgets('rejects empty and NUL-containing service/account probes independently of editable service', (
    tester,
  ) async {
    final controller = VaultShowcaseController();
    addTearDown(controller.dispose);
    controller.setService('');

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
      expect(controller.statusMessage, contains('Validation probe passed'));
    }
  });

  testWidgets('swapping controller via didUpdateWidget rebinds state, resyncs inputs, and disposes owned controllers',
      (tester) async {
    final first = VaultShowcaseController()
      ..setService('svc.alpha')
      ..setAccount('acct.alpha')
      ..setSecretText('secret-alpha');
    final second = VaultShowcaseController()
      ..setService('svc.beta')
      ..setAccount('acct.beta')
      ..setSecretText('secret-beta');
    addTearDown(first.dispose);
    addTearDown(second.dispose);

    // Start with internally owned controller (`controller: null`).
    await tester.pumpWidget(const SecureStoreShowcaseApp());
    expect(
      tester.widget<TextField>(find.byKey(const Key('account-field'))).controller?.text,
      'api-token',
    );

    // Swap from owned -> external `first`: inputs resync to `first`.
    await tester.pumpWidget(SecureStoreShowcaseApp(controller: first));
    await tester.pump();
    expect(
      tester.widget<TextField>(find.byKey(const Key('service-field'))).controller?.text,
      'svc.alpha',
    );
    expect(
      tester.widget<TextField>(find.byKey(const Key('account-field'))).controller?.text,
      'acct.alpha',
    );
    expect(
      tester.widget<TextField>(find.byKey(const Key('secret-field'))).controller?.text,
      'secret-alpha',
    );

    // Swap from external `first` -> external `second`: inputs resync to `second`, and `first` stays usable.
    await tester.pumpWidget(SecureStoreShowcaseApp(controller: second));
    await tester.pump();
    expect(
      tester.widget<TextField>(find.byKey(const Key('service-field'))).controller?.text,
      'svc.beta',
    );
    expect(
      tester.widget<TextField>(find.byKey(const Key('account-field'))).controller?.text,
      'acct.beta',
    );
    expect(
      tester.widget<TextField>(find.byKey(const Key('secret-field'))).controller?.text,
      'secret-beta',
    );

    // Mutations on `second` through the UI work against `second`, not `first`.
    await tapVisible(tester, find.text('Set UTF-8 Secret'));
    expect(second.memoryEntryCount, 1);
    expect(first.memoryEntryCount, 0);
  });
}
