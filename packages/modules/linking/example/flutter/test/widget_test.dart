import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:linking_showcase_flutter/main.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_linking_dart/web.dart';

Future<void> _scrollAndTap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('exercises URL presets, custom URL input, canOpenUrl, and openUrl', (tester) async {
    final adapter = InMemoryLinkingAdapter();
    final controller = LinkingShowcaseController(inMemoryAdapter: adapter);
    addTearDown(controller.dispose);

    await tester.pumpWidget(LinkingShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    expect(find.byKey(const Key('event-log-empty')), findsOneWidget);

    for (final preset in UrlPreset.all) {
      await _scrollAndTap(tester, find.byKey(Key(preset.keyName)));
      expect(controller.lastCanOpenResult, isTrue, reason: 'Expected allowed for ${preset.url}');
      await _scrollAndTap(tester, find.byKey(const Key('btn-open-url')));
      expect(controller.lastError, isNull);
    }

    expect(adapter.openedUrls, UrlPreset.all.map((p) => p.url).toList());
    expect(controller.openedCount, UrlPreset.all.length);

    // Custom unregistered scheme returns canOpenUrl == false and I/O Error on openUrl.
    final urlField = find.byKey(const Key('input-outgoing-url'));
    await tester.ensureVisible(urlField);
    await tester.enterText(urlField, 'nv-unregistered-xyz://open');
    await tester.pumpAndSettle();

    await _scrollAndTap(tester, find.byKey(const Key('btn-can-open')));
    expect(controller.lastCanOpenResult, isFalse);
    expect(find.text('canOpenUrl: Denied'), findsOneWidget);

    await _scrollAndTap(tester, find.byKey(const Key('btn-open-url')));
    expect(controller.lastError, contains('Error (${ModStatus.ioError.code}):'));
    expect(adapter.openedUrls.length, UrlPreset.all.length);
  });

  testWidgets('rejects every policy validation probe with exact invalidArg status', (tester) async {
    final adapter = InMemoryLinkingAdapter();
    final controller = LinkingShowcaseController(inMemoryAdapter: adapter);
    addTearDown(controller.dispose);

    await tester.pumpWidget(LinkingShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    final expectedPrefix = 'Error (${ModStatus.invalidArg.code}):';
    for (final probe in LinkingValidationProbe.values) {
      await _scrollAndTap(tester, find.byKey(Key(probe.keyName)));
      expect(
        controller.lastError,
        contains(expectedPrefix),
        reason: 'Expected invalidArg for ${probe.name}, got ${controller.lastError}',
      );
    }

    expect(find.byKey(const Key('status-error-banner')), findsOneWidget);
    expect(adapter.openedUrls, isEmpty);
    expect(controller.openedCount, 0);
  });

  testWidgets('exercises initialUrl, inbound deep-link listener, targeting, poll, and overflow', (
    tester,
  ) async {
    final adapter = InMemoryLinkingAdapter();
    final controller = LinkingShowcaseController(inMemoryAdapter: adapter);
    addTearDown(controller.dispose);

    await tester.pumpWidget(LinkingShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    // Launch URL replay deduplicates while undrained.
    await _scrollAndTap(tester, find.byKey(const Key('btn-simulate-initial')));
    await _scrollAndTap(tester, find.byKey(const Key('btn-simulate-initial')));
    expect(find.text('initialUrl: nvdemo://launch/welcome-1'), findsOneWidget);
    expect(controller.wakeCount, 2);

    await _scrollAndTap(tester, find.byKey(const Key('btn-take-next')));
    expect(find.text('Last drained: nvdemo://launch/welcome-1'), findsOneWidget);
    expect(controller.takeNextDeepLink(), isNull);

    // Queue entries for surface #2, broadcast (0), and surface #1, then discard surface #2.
    controller.simulateIncomingDeepLink('nvdemo://for-surface-2', targetSurfaceId: 2);
    controller.simulateIncomingDeepLink('nvdemo://broadcast-entry', targetSurfaceId: 0);
    controller.simulateIncomingDeepLink('nvdemo://for-surface-1', targetSurfaceId: 1);
    await tester.pumpAndSettle();

    await _scrollAndTap(tester, find.byKey(const Key('btn-discard-surface-2')));
    await _scrollAndTap(tester, find.byKey(const Key('btn-poll-all')));
    expect(controller.lastDrainedUrl, 'nvdemo://for-surface-1');
    expect(
      controller.drainedUrls.take(2).toList(),
      <String>['nvdemo://for-surface-1', 'nvdemo://broadcast-entry'],
    );

    // Overflow beyond NvDeepLinkPolicy.maxPendingUrls evicts oldest entries.
    final total = NvDeepLinkPolicy.maxPendingUrls + 2;
    for (var i = 0; i < total; i++) {
      controller.simulateIncomingDeepLink('nvdemo://burst/$i', targetSurfaceId: 0);
    }
    final drained = controller.pollDeepLinks();
    expect(drained.length, NvDeepLinkPolicy.maxPendingUrls);
    expect(drained.first, 'nvdemo://burst/2');
    expect(drained.last, 'nvdemo://burst/${total - 1}');
  });

  testWidgets('switching to Unbound Host surfaces unsupported status and Clear Log resets history', (
    tester,
  ) async {
    final controller = LinkingShowcaseController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(LinkingShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Unbound'));
    await tester.pumpAndSettle();
    expect(controller.driverMode, LinkingDriverMode.unsupported);

    await _scrollAndTap(tester, find.byKey(const Key('btn-open-url')));
    expect(controller.lastError, contains('Error (${ModStatus.unsupported.code}):'));
    expect(find.byKey(const Key('linking-event-log')), findsOneWidget);

    await _scrollAndTap(tester, find.byKey(const Key('btn-clear-log')));
    expect(find.byKey(const Key('event-log-empty')), findsOneWidget);
  });
}
