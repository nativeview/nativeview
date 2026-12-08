import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_native_component_flutter/nativeview_native_component_flutter.dart';
import 'package:nativeview_native_component_showcase/main.dart';
import 'package:nativeview_native_component_showcase/src/codec.dart';
import 'package:nativeview_native_component_showcase/src/controller.dart';
import 'package:nativeview_native_component_showcase/src/rating_card.dart';
import 'package:nativeview_native_component_showcase/src/screen.dart';
import 'package:nativeview_native_component_showcase/src/state.dart';

Widget _wrapScreen(Widget home) => MaterialApp(
      theme: ThemeData.dark(useMaterial3: true),
      home: home,
    );

void main() {
  testWidgets('initial render mounts registered RatingCard and unregistered placeholder', (
    tester,
  ) async {
    await tester.pumpWidget(const NativeComponentShowcaseApp());
    await tester.pumpAndSettle();

    expect(find.byType(NvCanvasView), findsOneWidget);
    expect(find.byType(RatingCardView), findsOneWidget);
    expect(find.byKey(const Key('rating-card-title')), findsOneWidget);
    expect(find.text('Release Readiness'), findsOneWidget);
    expect(find.byKey(const Key('rating-card-score')), findsOneWidget);
    expect(find.text('3/5'), findsOneWidget);
    expect(find.text('detailed'), findsOneWidget);
    expect(find.text('interactive'), findsOneWidget);
    expect(find.byKey(const Key('rating-card-detail')), findsOneWidget);

    expect(find.byType(NvNativeComponentPlaceholder), findsOneWidget);
    expect(
      find.text(nvNativeComponentPlaceholderLabel(kUnregisteredBannerComponent)),
      findsOneWidget,
    );
    expect(tester.takeException(), isNull);
  });

  testWidgets('tapping star emits onRate with decoded NvBinValue payload and updates rating & log', (
    tester,
  ) async {
    final controller = ShowcaseCanvasController(ShowcaseState());
    addTearDown(controller.dispose);

    await tester.pumpWidget(_wrapScreen(ShowcaseScreen(controller: controller)));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('rating-star-5')));
    await tester.pumpAndSettle();

    expect(controller.dispatchedEvents, hasLength(1));
    final ev = controller.dispatchedEvents.single;
    expect(ev.table, nvTableCustom);
    expect(ev.nodeId, kRatingCardNodeId);
    expect(ev.name, 'onRate');
    expect(ev.flags & nvEventFlagNoBubble, isNot(0));
    expect(ev.data, isNotNull);

    final decoded = decodeRatingCardRateEvent(ev.data!);
    expect(decoded.rating, 5);
    expect(decoded.previousRating, 3);
    expect(decoded.source, 'flutter');

    expect(find.text('5/5'), findsOneWidget);
    expect(find.textContaining('onRate=1'), findsOneWidget);
    expect(find.byKey(const Key('event-log')), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const Key('event-log')),
        matching: find.text('#1 onRate — rating=5, prev=3, source=flutter'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('tapping Reset emits onReset and resets rendered rating to zero', (tester) async {
    final controller = ShowcaseCanvasController(ShowcaseState());
    addTearDown(controller.dispose);

    await tester.pumpWidget(_wrapScreen(ShowcaseScreen(controller: controller)));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('rating-reset')));
    await tester.pumpAndSettle();

    expect(controller.dispatchedEvents, hasLength(1));
    final ev = controller.dispatchedEvents.single;
    expect(ev.table, nvTableCustom);
    expect(ev.nodeId, kRatingCardNodeId);
    expect(ev.name, 'onReset');
    expect(ev.data, isNull);
    expect(ev.flags & nvEventFlagNoBubble, isNot(0));

    expect(find.text('0/5'), findsOneWidget);
    expect(find.textContaining('onReset=1'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const Key('event-log')),
        matching: find.text('#1 onReset — rating -> 0'),
      ),
      findsOneWidget,
    );
  });

  testWidgets(
    'toggling interactive, variant, title, and accent updates props without recreating state',
    (tester) async {
      final controller = ShowcaseCanvasController(ShowcaseState());
      addTearDown(controller.dispose);

      await tester.pumpWidget(_wrapScreen(ShowcaseScreen(controller: controller)));
      await tester.pumpAndSettle();

      final stateBefore = tester.state<RatingCardViewState>(find.byType(RatingCardView));
      expect(stateBefore.didUpdateCount, 0);

      // Toggle interactive OFF: opacity becomes 0.55 and star taps do not emit.
      await tester.tap(find.byKey(const Key('ctrl-interactive')));
      await tester.pumpAndSettle();
      expect(find.text('readonly'), findsOneWidget);
      expect(find.textContaining('opacity=0.55'), findsOneWidget);

      await tester.tap(find.byKey(const Key('rating-star-5')));
      await tester.tap(find.byKey(const Key('rating-reset')));
      await tester.pump();
      expect(controller.dispatchedEvents, isEmpty);

      // Cycle variant to compact (detail row hides).
      await tester.tap(find.byKey(const Key('ctrl-variant')));
      await tester.pumpAndSettle();
      expect(find.text('compact'), findsOneWidget);
      expect(find.byKey(const Key('rating-card-detail')), findsNothing);

      // Cycle title and switch accent to Emerald.
      await tester.tap(find.byKey(const Key('ctrl-title')));
      await tester.pumpAndSettle();
      expect(find.text('Audio Engine Latency'), findsOneWidget);

      await tester.tap(find.byKey(const Key('ctrl-accent-emerald')));
      await tester.pumpAndSettle();
      expect(find.textContaining('accent=Emerald'), findsOneWidget);
      final filledStarIcon = tester.widget<Icon>(
        find.descendant(of: find.byKey(const Key('rating-star-1')), matching: find.byType(Icon)),
      );
      final expectedEmerald = NvNativeComponentPlaceholder.rgbaColor(kAccentPresets[1].rgba);
      expect(filledStarIcon.color, expectedEmerald.withValues(alpha: 0.55));

      final stateAfter = tester.state<RatingCardViewState>(find.byType(RatingCardView));
      expect(identical(stateBefore, stateAfter), isTrue);
      expect(stateAfter.didUpdateCount, 4);
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets('dynamic registry toggle and component rename live-swap placeholder and banner', (
    tester,
  ) async {
    await tester.pumpWidget(const NativeComponentShowcaseApp());
    await tester.pumpAndSettle();

    // Initially unregistered placeholder.
    expect(find.byType(NvNativeComponentPlaceholder), findsOneWidget);
    expect(find.byKey(const Key('registered-banner-$kUnregisteredBannerComponent')), findsNothing);

    // Register LegacyUnregisteredBanner in-place -> placeholder replaced by registered widget.
    await tester.tap(find.byKey(const Key('ctrl-register-legacy')));
    await tester.pumpAndSettle();
    expect(find.byType(NvNativeComponentPlaceholder), findsNothing);
    expect(find.byKey(const Key('registered-banner-$kUnregisteredBannerComponent')), findsOneWidget);

    // Unregister -> placeholder returns.
    await tester.tap(find.byKey(const Key('ctrl-register-legacy')));
    await tester.pumpAndSettle();
    expect(find.byType(NvNativeComponentPlaceholder), findsOneWidget);
    expect(find.byKey(const Key('registered-banner-$kUnregisteredBannerComponent')), findsNothing);

    // Swap secondary node name to registered StatusBanner -> overlay recreates with StatusBannerView.
    await tester.tap(find.byKey(const Key('ctrl-swap-secondary')));
    await tester.pumpAndSettle();
    expect(find.byType(NvNativeComponentPlaceholder), findsNothing);
    expect(find.byKey(const Key('registered-banner-$kStatusBannerComponent')), findsOneWidget);
    expect(find.textContaining('StatusBanner (registered-swap)'), findsOneWidget);

    // Swap back -> placeholder returns.
    await tester.tap(find.byKey(const Key('ctrl-swap-secondary')));
    await tester.pumpAndSettle();
    expect(find.byType(NvNativeComponentPlaceholder), findsOneWidget);
    expect(find.byKey(const Key('registered-banner-$kStatusBannerComponent')), findsNothing);
  });

  testWidgets('didUpdateWidget swaps controller cleanly and dispose leaks zero listeners', (
    tester,
  ) async {
    NvNativeComponentEmit? capturedEmit;
    final c1 = ShowcaseCanvasController(ShowcaseState());
    final c2 = ShowcaseCanvasController(ShowcaseState()..rating = 4);
    addTearDown(() {
      if (!c1.isDisposed) c1.dispose();
      if (!c2.isDisposed) c2.dispose();
    });

    await tester.pumpWidget(
      _wrapScreen(
        ShowcaseScreen(
          controller: c1,
          onRatingCardEmitCaptured: (emit) => capturedEmit = emit,
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(c1.hasActiveListeners, isTrue);
    expect(find.text('3/5'), findsOneWidget);
    expect(capturedEmit, isNotNull);

    // Swap controller via didUpdateWidget: c1 loses all listeners, c2 drives the mounted canvas.
    await tester.pumpWidget(
      _wrapScreen(
        ShowcaseScreen(
          controller: c2,
          onRatingCardEmitCaptured: (emit) => capturedEmit = emit,
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(c1.hasActiveListeners, isFalse);
    expect(c2.hasActiveListeners, isTrue);
    expect(find.text('4/5'), findsOneWidget);

    final staleEmit = capturedEmit!;
    // Unmount entire showcase cleanly: zero leaked listeners, stale emit drops safely.
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpAndSettle();
    expect(c1.isDisposed, isFalse);
    expect(c2.isDisposed, isFalse);
    expect(c2.hasActiveListeners, isFalse);
    expect(staleEmit('onReset'), isFalse);
    expect(c2.dispatchedEvents, isEmpty);
    expect(tester.takeException(), isNull);
  });

  testWidgets('didUpdateWidget handles null -> external -> null controller and registry swaps', (
    tester,
  ) async {
    final external1 = ShowcaseCanvasController(ShowcaseState()..rating = 5);
    final external2 = ShowcaseCanvasController(ShowcaseState()..rating = 2);
    final registry1 = NvNativeComponentRegistry<NvNativeComponentBuilder>();
    final registry2 = NvNativeComponentRegistry<NvNativeComponentBuilder>()
      ..register(
        kRatingCardComponent,
        (context, props, emit) => const Text('Custom Rating Builder', key: Key('custom-rating')),
      );
    addTearDown(() {
      if (!external1.isDisposed) external1.dispose();
      if (!external2.isDisposed) external2.dispose();
    });

    // 1. Start with null controller & null registry (widget owns controller).
    await tester.pumpWidget(_wrapScreen(const ShowcaseScreen()));
    await tester.pumpAndSettle();
    final owned1 =
        tester.widget<NvCanvasView>(find.byType(NvCanvasView)).controller as ShowcaseCanvasController;
    expect(owned1.isDisposed, isFalse);
    expect(find.text('3/5'), findsOneWidget);

    // 2. Swap null -> external1 controller and null -> empty registry1:
    //    owned1 is disposed; external1 is bound; defaults register on registry1.
    await tester.pumpWidget(_wrapScreen(ShowcaseScreen(controller: external1, registry: registry1)));
    await tester.pumpAndSettle();
    expect(owned1.isDisposed, isTrue);
    expect(external1.isDisposed, isFalse);
    expect(external1.hasActiveListeners, isTrue);
    expect(registry1.find(kRatingCardComponent), isNotNull);
    expect(find.text('5/5'), findsOneWidget);

    // 3. Swap external1 -> null controller and registry1 -> custom registry2:
    //    external1 is NOT disposed and loses listeners; fresh owned2 is created; registry2 renders.
    await tester.pumpWidget(_wrapScreen(ShowcaseScreen(registry: registry2)));
    await tester.pumpAndSettle();
    expect(external1.isDisposed, isFalse);
    expect(external1.hasActiveListeners, isFalse);
    final owned2 =
        tester.widget<NvCanvasView>(find.byType(NvCanvasView)).controller as ShowcaseCanvasController;
    expect(identical(owned1, owned2), isFalse);
    expect(owned2.isDisposed, isFalse);
    expect(find.byKey(const Key('custom-rating')), findsOneWidget);

    // 4. Swap null -> external2 controller and registry2 -> null registry:
    //    owned2 is disposed; external2 is bound; fresh default registry renders RatingCardView.
    await tester.pumpWidget(_wrapScreen(ShowcaseScreen(controller: external2)));
    await tester.pumpAndSettle();
    expect(owned2.isDisposed, isTrue);
    expect(external2.isDisposed, isFalse);
    expect(external2.hasActiveListeners, isTrue);
    expect(find.byKey(const Key('custom-rating')), findsNothing);
    expect(find.byType(RatingCardView), findsOneWidget);
    expect(find.text('2/5'), findsOneWidget);

    // 5. Unmount with external2 attached: external2 must NOT be disposed and leaks zero listeners.
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpAndSettle();
    expect(external2.isDisposed, isFalse);
    expect(external2.hasActiveListeners, isFalse);
    expect(tester.takeException(), isNull);
  });
}
