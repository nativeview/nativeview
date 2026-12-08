/// Ordered preset catalogs and declarative interaction definitions matching `HapticsSpec`.
library;

import 'package:nativeview_haptics_dart/nativeview_haptics_dart.dart';

/// Metadata for one [ImpactStyle] button.
final class ImpactPreset {
  const ImpactPreset({
    required this.style,
    required this.label,
    required this.keyName,
    required this.channelMapping,
    required this.prepareStyle,
  });

  final ImpactStyle style;
  final String label;
  final String keyName;
  final String channelMapping;
  final HapticStyle prepareStyle;
}

/// Metadata for one [NotificationHaptic] button.
final class NotificationPreset {
  const NotificationPreset({
    required this.kind,
    required this.label,
    required this.keyName,
    required this.channelMapping,
    required this.prepareStyle,
  });

  final NotificationHaptic kind;
  final String label;
  final String keyName;
  final String channelMapping;
  final HapticStyle prepareStyle;
}

/// Metadata for one [HapticStyle] pre-warm option.
final class PreparePreset {
  const PreparePreset({
    required this.style,
    required this.label,
  });

  final HapticStyle style;
  final String label;
}

/// Declarative UI interactions exercised by the Flutter showcase.
enum HapticInteraction {
  tap('Tap', 'interaction-tap', 'PressActivate -> selection()', HapticStyle.selection),
  pressDown('Press Down', 'interaction-press-down', 'PressDown -> impact(light)', HapticStyle.impactLight),
  toggleOn('Toggle On', 'interaction-toggle-on', 'Switch On -> interaction(toggleOn)', HapticStyle.toggleOn),
  toggleOff('Toggle Off', 'interaction-toggle-off', 'Switch Off -> interaction(toggleOff)', HapticStyle.toggleOff),
  longPress('Long Press', 'interaction-long-press', 'LongPress -> interaction(longPress)', HapticStyle.longPress),
  snap('Scroll Snap', 'interaction-snap', 'Detent Settle -> selection()', HapticStyle.selection);

  const HapticInteraction(this.label, this.keyName, this.detail, this.prepareStyle);

  final String label;
  final String keyName;
  final String detail;
  final HapticStyle prepareStyle;
}

/// Static catalogs for all `HapticsSpec` enums.
abstract final class HapticsCatalog {
  static const List<ImpactPreset> impacts = <ImpactPreset>[
    ImpactPreset(
      style: ImpactStyle.light,
      label: 'Light',
      keyName: 'impact-light',
      channelMapping: 'lightImpact',
      prepareStyle: HapticStyle.impactLight,
    ),
    ImpactPreset(
      style: ImpactStyle.medium,
      label: 'Medium',
      keyName: 'impact-medium',
      channelMapping: 'mediumImpact',
      prepareStyle: HapticStyle.impactMedium,
    ),
    ImpactPreset(
      style: ImpactStyle.heavy,
      label: 'Heavy',
      keyName: 'impact-heavy',
      channelMapping: 'heavyImpact',
      prepareStyle: HapticStyle.impactHeavy,
    ),
    ImpactPreset(
      style: ImpactStyle.soft,
      label: 'Soft',
      keyName: 'impact-soft',
      channelMapping: 'lightImpact',
      prepareStyle: HapticStyle.impactSoft,
    ),
    ImpactPreset(
      style: ImpactStyle.rigid,
      label: 'Rigid',
      keyName: 'impact-rigid',
      channelMapping: 'heavyImpact',
      prepareStyle: HapticStyle.impactRigid,
    ),
  ];

  static const List<NotificationPreset> notifications = <NotificationPreset>[
    NotificationPreset(
      kind: NotificationHaptic.success,
      label: 'Success',
      keyName: 'notify-success',
      channelMapping: 'lightImpact',
      prepareStyle: HapticStyle.notificationSuccess,
    ),
    NotificationPreset(
      kind: NotificationHaptic.warning,
      label: 'Warning',
      keyName: 'notify-warning',
      channelMapping: 'mediumImpact',
      prepareStyle: HapticStyle.notificationWarning,
    ),
    NotificationPreset(
      kind: NotificationHaptic.error,
      label: 'Error',
      keyName: 'notify-error',
      channelMapping: 'heavyImpact',
      prepareStyle: HapticStyle.notificationError,
    ),
  ];

  static const List<PreparePreset> prepareStyles = <PreparePreset>[
    PreparePreset(style: HapticStyle.selection, label: 'Selection'),
    PreparePreset(style: HapticStyle.impactLight, label: 'Impact Light'),
    PreparePreset(style: HapticStyle.impactMedium, label: 'Impact Medium'),
    PreparePreset(style: HapticStyle.impactHeavy, label: 'Impact Heavy'),
    PreparePreset(style: HapticStyle.impactSoft, label: 'Impact Soft'),
    PreparePreset(style: HapticStyle.impactRigid, label: 'Impact Rigid'),
    PreparePreset(style: HapticStyle.notificationSuccess, label: 'Notify Success'),
    PreparePreset(style: HapticStyle.notificationWarning, label: 'Notify Warning'),
    PreparePreset(style: HapticStyle.notificationError, label: 'Notify Error'),
    PreparePreset(style: HapticStyle.toggleOn, label: 'Toggle On'),
    PreparePreset(style: HapticStyle.toggleOff, label: 'Toggle Off'),
    PreparePreset(style: HapticStyle.longPress, label: 'Long Press'),
  ];

  static String impactLabel(ImpactStyle style) =>
      impacts.firstWhere((p) => p.style == style).label;

  static String notificationLabel(NotificationHaptic kind) =>
      notifications.firstWhere((p) => p.kind == kind).label;

  static String interactionLabel(InteractionHaptic kind) => switch (kind) {
        InteractionHaptic.toggleOn => 'Toggle On',
        InteractionHaptic.toggleOff => 'Toggle Off',
        InteractionHaptic.longPress => 'Long Press',
      };

  static String prepareLabel(HapticStyle style) =>
      prepareStyles.firstWhere((p) => p.style == style).label;

  static HapticStyle prepareStyleForImpact(ImpactStyle style) => switch (style) {
        ImpactStyle.light => HapticStyle.impactLight,
        ImpactStyle.medium => HapticStyle.impactMedium,
        ImpactStyle.heavy => HapticStyle.impactHeavy,
        ImpactStyle.soft => HapticStyle.impactSoft,
        ImpactStyle.rigid => HapticStyle.impactRigid,
      };

  static HapticStyle prepareStyleForNotification(NotificationHaptic kind) => switch (kind) {
        NotificationHaptic.success => HapticStyle.notificationSuccess,
        NotificationHaptic.warning => HapticStyle.notificationWarning,
        NotificationHaptic.error => HapticStyle.notificationError,
      };

  static HapticStyle prepareStyleForInteraction(InteractionHaptic kind) => switch (kind) {
        InteractionHaptic.toggleOn => HapticStyle.toggleOn,
        InteractionHaptic.toggleOff => HapticStyle.toggleOff,
        InteractionHaptic.longPress => HapticStyle.longPress,
      };
}
