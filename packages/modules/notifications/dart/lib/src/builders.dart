/// Ergonomic constructors for Notifications v2 spec types, mirroring the Rust
/// `nativeview_notifications` builders (`NotificationRequest::new`, `NotificationAction::button`, ...).
///
/// The generated spec classes require every field; these helpers fill the same defaults as Rust.
library;

import 'dart:typed_data';

import 'notifications_hybrid_types.generated.dart';

/// Immediate, normal-urgency notification request with `id` and `title`.
NotificationRequest notificationRequest(
  String id,
  String title, {
  String body = '',
  String? subtitle,
  String? tag,
  String? channelId,
  NotificationUrgency urgency = NotificationUrgency.normal,
  bool silent = false,
  int? badge,
  String? url,
  NotificationTrigger? trigger,
  List<NotificationAction> actions = const <NotificationAction>[],
  List<NotificationAttachment> attachments = const <NotificationAttachment>[],
  List<NotificationDataEntry> data = const <NotificationDataEntry>[],
  LiveNotification? live,
}) =>
    NotificationRequest(
      id: id,
      title: title,
      body: body,
      subtitle: subtitle,
      tag: tag,
      channelId: channelId,
      urgency: urgency,
      silent: silent,
      badge: badge,
      url: url,
      trigger: trigger,
      actions: actions,
      attachments: attachments,
      data: data,
      live: live,
    );

/// Live-session descriptor attached to [NotificationRequest.live].
LiveNotification liveNotification({
  LivePhase phase = LivePhase.active,
  int rev = 0,
  String? compactLabel,
  LiveProgress? progress,
  LiveTimer? timer,
  int? staleAfterEpochS,
  int? dismissAfterEpochS,
  String? kind,
  Uint8List? stateBytes,
}) =>
    LiveNotification(
      phase: phase,
      rev: rev,
      compactLabel: compactLabel,
      progress: progress,
      timer: timer,
      staleAfterEpochS: staleAfterEpochS,
      dismissAfterEpochS: dismissAfterEpochS,
      kind: kind,
      stateBytes: stateBytes ?? Uint8List(0),
    );

/// Progress descriptor for [LiveNotification.progress].
LiveProgress liveProgress({
  double? value,
  int? accentRgba,
  List<LiveProgressSegment> segments = const <LiveProgressSegment>[],
  List<LiveProgressMilestone> milestones = const <LiveProgressMilestone>[],
  bool? fillByProgress,
  LiveProgressIcons? icons,
}) =>
    LiveProgress(
      value: value,
      accentRgba: accentRgba,
      segments: segments,
      milestones: milestones,
      fillByProgress: fillByProgress,
      icons: icons,
    );

/// Standard action button (foreground by default; set [foreground] `false` to handle in background).
NotificationAction notificationButton(
  String id,
  String label, {
  bool destructive = false,
  bool foreground = true,
}) =>
    NotificationAction(
      id: id,
      label: label,
      kind: NotificationActionKind.button,
      destructive: destructive,
      foreground: foreground,
      inputPlaceholder: null,
      submitLabel: null,
    );

/// Inline text-reply action (`UNTextInputNotificationAction` / Android `RemoteInput`), handled in
/// the background by default; set [foreground] `true` to open the app on submit.
NotificationAction notificationTextInput(
  String id,
  String label, {
  required String placeholder,
  String submitLabel = 'Send',
  bool foreground = false,
}) =>
    NotificationAction(
      id: id,
      label: label,
      kind: NotificationActionKind.textInput,
      destructive: false,
      foreground: foreground,
      inputPlaceholder: placeholder,
      submitLabel: submitLabel,
    );

/// Normal-urgency, vibrating, badge-enabled notification channel.
NotificationChannelSpec notificationChannel(
  String id,
  String name, {
  String? description,
  NotificationUrgency urgency = NotificationUrgency.normal,
  bool silent = false,
  bool vibration = true,
  bool showBadge = true,
  String? groupId,
}) =>
    NotificationChannelSpec(
      id: id,
      name: name,
      description: description,
      urgency: urgency,
      silent: silent,
      vibration: vibration,
      showBadge: showBadge,
      groupId: groupId,
    );

/// Event record with optional action/reply/url/data fields defaulted to empty. [foreground]
/// defaults to `true` for clicks and replies and `false` for dismissals.
NotificationEventRecord notificationEvent(
  NotificationEventKind kind,
  String id, {
  String? actionId,
  int? actionIndex,
  String? replyText,
  String? url,
  List<NotificationDataEntry> data = const <NotificationDataEntry>[],
  bool isRemote = false,
  bool? foreground,
}) =>
    NotificationEventRecord(
      kind: kind,
      id: id,
      actionId: actionId,
      actionIndex: actionIndex,
      replyText: replyText,
      url: url,
      data: data,
      isRemote: isRemote,
      foreground: foreground ?? kind != NotificationEventKind.dismissed,
    );

/// Push registration configuration (all fields optional).
PushRegisterConfig pushRegisterConfig({
  String? vapidPublicKey,
  String? serviceWorkerPath,
  bool requestProvisional = false,
}) =>
    PushRegisterConfig(
      vapidPublicKey: vapidPublicKey,
      serviceWorkerPath: serviceWorkerPath,
      requestProvisional: requestProvisional,
    );

/// Whether [a] and [b] describe the same push registration (generated records compare by identity).
bool samePushRegistration(PushRegistration a, PushRegistration b) =>
    a.transport == b.transport &&
    a.token == b.token &&
    a.webPushP256dh == b.webPushP256dh &&
    a.webPushAuth == b.webPushAuth &&
    a.sandbox == b.sandbox;

/// Capability advertisement with every feature off (hosts that render nothing beyond basic alerts).
NotificationsCapabilities notificationsCapabilities({
  bool supportsScheduling = false,
  bool supportsRepeatingSchedule = false,
  bool supportsActionButtons = false,
  bool supportsInlineReply = false,
  bool supportsChannels = false,
  bool supportsAttachments = false,
  bool supportsAppBadge = false,
  bool supportsRemotePush = false,
  bool supportsSilentPush = false,
  bool supportsForegroundPolicy = false,
  bool supportsSandboxedPortal = false,
  int maxActions = 0,
  int maxAttachments = 0,
  PushTransportKind pushTransport = PushTransportKind.none,
  LiveSurfaceKind liveSurface = LiveSurfaceKind.none,
  bool supportsLivePromoted = false,
  bool supportsLiveProgress = false,
  bool supportsLiveTimer = false,
}) =>
    NotificationsCapabilities(
      supportsScheduling: supportsScheduling,
      supportsRepeatingSchedule: supportsRepeatingSchedule,
      supportsActionButtons: supportsActionButtons,
      supportsInlineReply: supportsInlineReply,
      supportsChannels: supportsChannels,
      supportsAttachments: supportsAttachments,
      supportsAppBadge: supportsAppBadge,
      supportsRemotePush: supportsRemotePush,
      supportsSilentPush: supportsSilentPush,
      supportsForegroundPolicy: supportsForegroundPolicy,
      supportsSandboxedPortal: supportsSandboxedPortal,
      maxActions: maxActions,
      maxAttachments: maxAttachments,
      pushTransport: pushTransport,
      liveSurface: liveSurface,
      supportsLivePromoted: supportsLivePromoted,
      supportsLiveProgress: supportsLiveProgress,
      supportsLiveTimer: supportsLiveTimer,
      reserved0: 0,
      reserved1: 0,
    );

/// Shows banner, sound (unless `silent`), badge, and list entry while foregrounded.
const ForegroundPresentation foregroundPresentationAll =
    ForegroundPresentation(showBanner: true, playSound: true, updateBadge: true, addToList: true);

/// Suppresses foreground banners, sounds, badges, and list entries.
const ForegroundPresentation foregroundPresentationSuppressed =
    ForegroundPresentation(showBanner: false, playSound: false, updateBadge: false, addToList: false);
