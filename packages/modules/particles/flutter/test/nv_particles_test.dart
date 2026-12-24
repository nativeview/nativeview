import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_particles_flutter/nativeview_particles_flutter.dart';

void main() {
  testWidgets('standalone NvParticles runs ticker during burst, fires onBurstComplete, and stops at 0 Hz',
      (tester) async {
    var completed = 0;
    final key = GlobalKey<NvParticlesState>();

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 320,
          height: 240,
          child: NvParticles(
            key: key,
            props: ParticlesProps.confetti(burstSeq: 0, count: 40).copyWith(lifetimeMs: 300),
            onBurstComplete: () => completed++,
          ),
        ),
      ),
    );

    // Idle at burstSeq = 0 -> 0 Hz ticker.
    expect(key.currentState!.activeParticleCount, 0);
    expect(key.currentState!.isTickerActive, isFalse);

    // Trigger burstSeq = 1.
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 320,
          height: 240,
          child: NvParticles(
            key: key,
            props: ParticlesProps.confetti(burstSeq: 1, count: 40).copyWith(lifetimeMs: 300),
            onBurstComplete: () => completed++,
          ),
        ),
      ),
    );

    expect(key.currentState!.activeParticleCount, 40);
    expect(key.currentState!.isTickerActive, isTrue);

    // Advance past max lifetime (300ms * 1.28 = 384ms).
    for (var i = 0; i < 35; i++) {
      await tester.pump(const Duration(milliseconds: 20));
    }

    expect(key.currentState!.activeParticleCount, 0);
    expect(key.currentState!.isTickerActive, isFalse);
    expect(completed, 1);
  });

  testWidgets('NvParticles.preset configures reduced motion and passes touches through to child',
      (tester) async {
    var tapped = 0;
    final key = GlobalKey<NvParticlesState>();

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 300,
          height: 200,
          child: NvParticles.preset(
            NvParticlesPreset.sparkles,
            key: key,
            burstSeq: 1,
            reducedMotion: true,
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: () => tapped++,
              child: const SizedBox.expand(),
            ),
          ),
        ),
      ),
    );

    expect(
      key.currentState!.activeParticleCount,
      lessThanOrEqualTo(NvParticlesPolicy.particlesReducedMotionMaxCount),
    );
    await tester.tapAt(const Offset(150, 100));
    expect(tapped, 1);
  });
}
