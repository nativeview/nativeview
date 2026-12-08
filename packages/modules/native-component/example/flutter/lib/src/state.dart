/// Reactive showcase state, presets, and event log for the `native_component` Flutter showcase.
library;

import 'codec.dart';

/// Registered primary Fabric component name matching `specs/RatingCardNativeComponent.ts`.
const String kRatingCardComponent = 'RatingCard';

/// Initially unregistered component name rendering [NvNativeComponentPlaceholder].
const String kUnregisteredBannerComponent = 'LegacyUnregisteredBanner';

/// Registered alternate component name swapped onto the secondary node on demand.
const String kStatusBannerComponent = 'StatusBanner';

/// Built-in title presets matching `packages/modules/native-component/example/src/state.rs`.
const List<String> kTitlePresets = <String>[
  'Release Readiness',
  'Audio Engine Latency',
  'Offline Sync Reliability',
];

/// Named accent color preset packed in engine RGBA word order (`r | g << 8 | b << 16 | a << 24`).
final class AccentPreset {
  const AccentPreset({
    required this.keyId,
    required this.label,
    required this.rgba,
  });

  final String keyId;
  final String label;
  final int rgba;
}

/// Accent presets matching `packages/modules/native-component/example/src/state.rs`.
const List<AccentPreset> kAccentPresets = <AccentPreset>[
  AccentPreset(keyId: 'amber', label: 'Amber', rgba: 0xFF0B9EF5), // rgb(245, 158, 11)
  AccentPreset(keyId: 'emerald', label: 'Emerald', rgba: 0xFF81B910), // rgb(16, 185, 129)
  AccentPreset(keyId: 'sky', label: 'Sky', rgba: 0xFFF8BD38), // rgb(56, 189, 248)
];

/// One recorded custom event received by the host scene controller.
final class ShowcaseEventEntry {
  const ShowcaseEventEntry({
    required this.sequence,
    required this.name,
    required this.detail,
  });

  final int sequence;
  final String name;
  final String detail;

  String format() => '#$sequence $name — $detail';
}

/// Mutable state driving both the `NvSceneTree` props and the inspector readouts.
final class ShowcaseState {
  int titleIndex = 0;
  int rating = 3;
  int maxRating = 5;
  bool interactive = true;
  String variant = 'detailed';
  int accentIndex = 0;
  double highlightOpacity = 1.0;

  String secondaryComponentName = kUnregisteredBannerComponent;
  bool legacyBannerRegistered = false;

  int rateEventCount = 0;
  int resetEventCount = 0;
  String lastOp = 'Initialized';
  final List<ShowcaseEventEntry> eventLog = <ShowcaseEventEntry>[];

  String get title => kTitlePresets[titleIndex % kTitlePresets.length];

  AccentPreset get accent => kAccentPresets[accentIndex % kAccentPresets.length];

  RatingCardProps toRatingCardProps() => RatingCardProps(
        title: title,
        rating: rating,
        maxRating: maxRating,
        interactive: interactive,
        variant: variant,
        accentColor: accent.rgba,
        highlightOpacity: highlightOpacity,
      );

  void toggleInteractive() {
    interactive = !interactive;
    highlightOpacity = interactive ? 1.0 : 0.55;
    lastOp = 'Interactive -> $interactive';
  }

  void cycleVariant() {
    variant = variant == 'detailed' ? 'compact' : 'detailed';
    lastOp = 'Variant -> $variant';
  }

  void cycleTitle() {
    titleIndex = (titleIndex + 1) % kTitlePresets.length;
    lastOp = 'Title -> $title';
  }

  void selectAccent(int index) {
    accentIndex = index % kAccentPresets.length;
    lastOp = 'Accent -> ${accent.label}';
  }

  void toggleSecondaryComponentName() {
    secondaryComponentName = secondaryComponentName == kUnregisteredBannerComponent
        ? kStatusBannerComponent
        : kUnregisteredBannerComponent;
    lastOp = 'Secondary node -> $secondaryComponentName';
  }

  void applyRateEvent(RatingCardRateEvent event) {
    rating = event.rating.clamp(0, maxRating);
    rateEventCount++;
    final seq = rateEventCount + resetEventCount;
    final detail = 'rating=$rating, prev=${event.previousRating}, source=${event.source}';
    eventLog.insert(0, ShowcaseEventEntry(sequence: seq, name: 'onRate', detail: detail));
    if (eventLog.length > 8) {
      eventLog.removeLast();
    }
    lastOp = 'Host onRate ($rating/$maxRating via ${event.source})';
  }

  void applyResetEvent() {
    rating = 0;
    resetEventCount++;
    final seq = rateEventCount + resetEventCount;
    eventLog.insert(0, ShowcaseEventEntry(sequence: seq, name: 'onReset', detail: 'rating -> 0'));
    if (eventLog.length > 8) {
      eventLog.removeLast();
    }
    lastOp = 'Host onReset';
  }

  String propsSummary() =>
      'Props: title="$title" | rating=$rating/$maxRating | '
      'interactive=$interactive | variant=$variant | '
      'accent=${accent.label} | opacity=${highlightOpacity.toStringAsFixed(2)}';

  String eventsSummary() {
    final last = eventLog.isEmpty ? '(none)' : eventLog.first.format();
    return 'Host Events: onRate=$rateEventCount | onReset=$resetEventCount | Last: $last';
  }
}
