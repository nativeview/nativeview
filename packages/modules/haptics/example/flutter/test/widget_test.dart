import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_haptics_dart/nativeview_haptics_dart.dart';
import 'package:nativeview_haptics_showcase/main.dart';

final class _RecordingHapticsAdapter implements HapticsPlatformAdapter {
  final List<String> calls = <String>[];

  @override
  void impact(ImpactStyle style) => calls.add('impact:${style.name}');

  @override
  void notification(NotificationHaptic kind) => calls.add('notification:${kind.name}');

  @override
  void selection() => calls.add('selection');

  @override
  void interaction(InteractionHaptic kind) => calls.add('interaction:${kind.name}');

  @override
  void prepare(HapticStyle style) => calls.add('prepare:${style.name}');
}

void main() {
  testWidgets('taps across impact, notification, selection, interaction, and prepare update live event log',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(960, 1200);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final recorder = _RecordingHapticsAdapter();
    final controller = HapticsShowcaseController(adapter: recorder);
    addTearDown(controller.dispose);

    await tester.pumpWidget(HapticsShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey<String>('event-log-empty')), findsOneWidget);

    // 1. Tap all 5 impact style buttons.
    for (final preset in HapticsCatalog.impacts) {
      final button = find.byKey(ValueKey<String>(preset.keyName));
      await tester.ensureVisible(button);
      await tester.tap(button);
      await tester.pumpAndSettle();
    }

    // 2. Tap all 3 notification buttons + selection click.
    for (final preset in HapticsCatalog.notifications) {
      final button = find.byKey(ValueKey<String>(preset.keyName));
      await tester.ensureVisible(button);
      await tester.tap(button);
      await tester.pumpAndSettle();
    }
    final selectionButton = find.byKey(const ValueKey<String>('action-selection'));
    await tester.ensureVisible(selectionButton);
    await tester.tap(selectionButton);
    await tester.pumpAndSettle();

    // 3. Exercise declarative interactions: tap, press down, long press, switch on/off, snap detent.
    for (final interaction in <HapticInteraction>[
      HapticInteraction.tap,
      HapticInteraction.pressDown,
      HapticInteraction.longPress,
    ]) {
      final button = find.byKey(ValueKey<String>(interaction.keyName));
      await tester.ensureVisible(button);
      await tester.tap(button);
      await tester.pumpAndSettle();
    }

    final toggleSwitch = find.byKey(const ValueKey<String>('interaction-toggle-switch'));
    await tester.ensureVisible(toggleSwitch);
    await tester.tap(toggleSwitch);
    await tester.pumpAndSettle();
    await tester.tap(toggleSwitch);
    await tester.pumpAndSettle();

    final detent4 = find.byKey(const ValueKey<String>('snap-detent-4'));
    await tester.ensureVisible(detent4);
    await tester.tap(detent4);
    await tester.pumpAndSettle();

    // 4. Exercise prepare selected + prepare all 12 styles.
    final prepareSelected = find.byKey(const ValueKey<String>('action-prepare-selected'));
    await tester.ensureVisible(prepareSelected);
    await tester.tap(prepareSelected);
    await tester.pumpAndSettle();

    final prepareAll = find.byKey(const ValueKey<String>('action-prepare-all'));
    await tester.ensureVisible(prepareAll);
    await tester.tap(prepareAll);
    await tester.pumpAndSettle();

    expect(recorder.calls, <String>[
      'impact:light',
      'impact:medium',
      'impact:heavy',
      'impact:soft',
      'impact:rigid',
      'notification:success',
      'notification:warning',
      'notification:error',
      'selection',
      'selection',
      'impact:light',
      'interaction:longPress',
      'interaction:toggleOn',
      'interaction:toggleOff',
      'selection',
      'prepare:impactMedium',
      ...HapticsCatalog.prepareStyles.map((p) => 'prepare:${p.style.name}'),
    ]);

    expect(controller.totalFiredCount, 15);
    expect(controller.preparedCount, 13);
    expect(find.byKey(const ValueKey<String>('haptics-event-log')), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const ValueKey<String>('badge-fires')),
        matching: find.text('Fires: 15'),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: find.byKey(const ValueKey<String>('badge-prepared')),
        matching: find.text('Prepared: 13'),
      ),
      findsOneWidget,
    );

    // 5. Clear log resets history cleanly.
    final clearLog = find.byKey(const ValueKey<String>('action-clear-log'));
    await tester.ensureVisible(clearLog);
    await tester.tap(clearLog);
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey<String>('event-log-empty')), findsOneWidget);
  });

  testWidgets('mute suppresses dispatch and UnsupportedHapticsAdapter surfaces error cleanly',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(960, 1200);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final recorder = _RecordingHapticsAdapter();
    final controller = HapticsShowcaseController(adapter: recorder);
    addTearDown(controller.dispose);

    await tester.pumpWidget(HapticsShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    final muteSwitch = find.byKey(const ValueKey<String>('toggle-mute'));
    await tester.tap(muteSwitch);
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const ValueKey<String>('impact-heavy')));
    await tester.pumpAndSettle();

    expect(recorder.calls, isEmpty);
    expect(controller.totalFiredCount, 0);
    expect(controller.events.single.status, HapticEventStatus.muted);

    // Verify default UnsupportedHapticsAdapter from nativeview_haptics_dart logs errors cleanly.
    final unsupportedController = HapticsShowcaseController(
      adapter: const UnsupportedHapticsAdapter(),
    );
    addTearDown(unsupportedController.dispose);
    await tester.pumpWidget(HapticsShowcaseApp(controller: unsupportedController));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const ValueKey<String>('impact-light')));
    await tester.pumpAndSettle();

    expect(unsupportedController.totalFiredCount, 0);
    expect(unsupportedController.lastError, isNotNull);
    expect(unsupportedController.events.single.status, HapticEventStatus.failed);
    expect(find.byKey(const ValueKey<String>('capability-last-error')), findsOneWidget);
  });

  testWidgets('default FlutterHapticsAdapter invokes Flutter platform HapticFeedback channel cleanly',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(960, 1200);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final platformCalls = <MethodCall>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (MethodCall call) async {
        platformCalls.add(call);
        return null;
      },
    );
    addTearDown(() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      );
    });

    await tester.pumpWidget(const HapticsShowcaseApp());
    await tester.pumpAndSettle();

    for (final keyName in const <String>[
      'impact-light',
      'impact-medium',
      'impact-heavy',
      'action-selection',
      'interaction-long-press',
    ]) {
      final target = find.byKey(ValueKey<String>(keyName));
      await tester.ensureVisible(target);
      await tester.tap(target);
      await tester.pumpAndSettle();
    }

    expect(
      platformCalls.where((c) => c.method == 'HapticFeedback.vibrate').map((c) => c.arguments).toList(),
      <Object?>[
        'HapticFeedbackType.lightImpact',
        'HapticFeedbackType.mediumImpact',
        'HapticFeedbackType.heavyImpact',
        'HapticFeedbackType.selectionClick',
        null,
      ],
    );
  });
}
