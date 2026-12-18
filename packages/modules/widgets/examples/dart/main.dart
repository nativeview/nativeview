import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_widgets_dart/web.dart';

final class _DemoWidgetsLocal implements WidgetsHostLocalProvider {
  final List<String?> reloads = [];
  @override
  void reloadTimelines(String? kind) => reloads.add(kind);
  @override
  List<ActiveWidgetInfo> activeWidgets() => const [
        ActiveWidgetInfo(kind: 'todos', family: 1, instanceId: 'todos:0'),
      ];
  @override
  String sharedContainerDir() => '/tmp/nv-widgets-demo';
  @override
  String startLiveActivity(LiveActivityStartRequest req) => 'act-1';
  @override
  void updateLiveActivity(LiveActivityUpdateRequest req) {}
  @override
  void endLiveActivity(LiveActivityEndRequest req) {}
  @override
  LiveActivityCapabilities liveActivityCapabilities() => const LiveActivityCapabilities(
        supported: true,
        enabled: true,
        promotedEnabled: true,
        supportsProgressStyle: true,
        supportsRemotePush: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
      );
  @override
  List<ActiveLiveActivityInfo> activeLiveActivities() => const [];
}

void main() {
  final provider = _DemoWidgetsLocal();
  NvServiceRegistry.registerProvider(WidgetsHostDirectConstants.serviceId, provider);

  // #region quickstart
  final widgets = WidgetsHostClient();
  final dir = widgets.sharedContainerDir();
  widgets.reloadTimelines('todos');
  final active = widgets.activeWidgets();
  // #endregion quickstart

  if (dir != '/tmp/nv-widgets-demo' || active.length != 1 || provider.reloads.single != 'todos') {
    throw StateError('unexpected widgets state');
  }
  NvServiceRegistry.clear();
  print('Dart WidgetsHostClient example passed');
}
