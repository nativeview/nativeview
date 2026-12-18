import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_desktop_menu_dart/nativeview_desktop_menu_dart.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

MenuItemSpec _action(int id, int parentId, String label, [String accel = '']) =>
    MenuItemSpec(
      id: id,
      parentId: parentId,
      kind: MenuItemKind.action,
      role: PredefinedMenuRole.none,
      label: label,
      accelerator: accel,
      enabled: true,
      checked: false,
      radioGroup: 0,
    );

final class _MemoryDesktopMenuLocal implements DesktopMenuLocalProvider {
  List<MenuItemSpec> appMenu = [];
  final Map<int, List<MenuItemSpec>> windowMenus = {};
  final Map<int, TrayIconSpec> trays = {};
  ContextMenuRequest? lastContext;

  @override
  DesktopMenuCapabilities capabilities() => const DesktopMenuCapabilities(
        hasAppMenuBar: true,
        hasWindowMenuBar: true,
        hasNativeContextMenu: true,
        hasSystemTray: true,
        hasTrayTitle: true,
        hasTrayAnchorRect: true,
        hasTraySplitClicks: true,
        reserved: 0,
      );

  @override
  void setAppMenu(List<MenuItemSpec> items) => appMenu = List.of(items);

  @override
  void setWindowMenu(int surfaceId, List<MenuItemSpec> items) =>
      windowMenus[surfaceId] = List.of(items);

  @override
  void updateItem(MenuItemPatch patch) {
    final idx = appMenu.indexWhere((i) => i.id == patch.itemId);
    if (idx < 0) throw DirectException(ModStatus.invalidArg.code, 'unknown item');
    final cur = appMenu[idx];
    appMenu[idx] = MenuItemSpec(
      id: cur.id,
      parentId: cur.parentId,
      kind: cur.kind,
      role: cur.role,
      label: patch.label ?? cur.label,
      accelerator: cur.accelerator,
      enabled: patch.enabled ?? cur.enabled,
      checked: patch.checked ?? cur.checked,
      radioGroup: cur.radioGroup,
    );
  }

  @override
  void showContextMenu(ContextMenuRequest req) => lastContext = req;

  @override
  void setTrayIcon(TrayIconSpec spec) => trays[spec.trayId] = spec;

  @override
  void updateTrayIcon(TrayIconPatch patch) {
    final cur = trays[patch.trayId];
    if (cur == null) throw DirectException(ModStatus.invalidArg.code, 'unknown tray');
    trays[patch.trayId] = TrayIconSpec(
      trayId: cur.trayId,
      title: patch.title ?? cur.title,
      tooltip: patch.tooltip ?? cur.tooltip,
      accessibleLabel: cur.accessibleLabel,
      iconFrames: cur.iconFrames,
      isTemplate: cur.isTemplate,
      visible: patch.visible ?? cur.visible,
      menuOnLeftClick: cur.menuOnLeftClick,
      menuItems: cur.menuItems,
    );
  }

  @override
  void removeTrayIcon(int trayId) => trays.remove(trayId);

  @override
  TrayAnchorRect? getTrayAnchorRect(int trayId) {
    if (!trays.containsKey(trayId)) return null;
    return const TrayAnchorRect(
      x: 1200,
      y: 0,
      width: 24,
      height: 24,
      scaleFactor: 2,
      displayId: 1,
      barEdge: BarEdge.top,
      isExact: true,
      reserved0: 0,
      reserved1: 0,
    );
  }
}

final class _WireDesktopMenuTransport implements NvServiceTransport {
  final _MemoryDesktopMenuLocal backend = _MemoryDesktopMenuLocal();
  final List<StreamController<NvRawHostEvent>> _subs = [];
  int cancelCount = 0;

  int get activeSubscribers => _subs.length;

  void emitRaw(int eventId, Uint8List payload) {
    final ev = NvRawHostEvent(
      serviceId: DesktopMenuDirectConstants.serviceId,
      eventId: eventId,
      flags: 0,
      payload: payload,
    );
    for (final c in List<StreamController<NvRawHostEvent>>.from(_subs)) {
      if (!c.isClosed) c.add(ev);
    }
  }

  Future<void> closeAll() async {
    for (final c in List<StreamController<NvRawHostEvent>>.from(_subs)) {
      await c.close();
    }
    _subs.clear();
  }

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final w = WireWriter();
    if (methodId == DesktopMenuDirectConstants.methodCapabilities) {
      backend.capabilities().encodeWire(w);
      return w.toBytes();
    }
    if (methodId == DesktopMenuDirectConstants.methodSetTrayIcon) {
      final r = WireReader(request);
      final spec = TrayIconSpec.decodeWire(r);
      r.requireEnd();
      backend.setTrayIcon(spec);
      return Uint8List(0);
    }
    if (methodId == DesktopMenuDirectConstants.methodGetTrayAnchorRect) {
      final r = WireReader(request);
      final id = r.readU32();
      r.requireEnd();
      final rect = backend.getTrayAnchorRect(id);
      if (rect != null) {
        w.putBool(true);
        rect.encodeWire(w);
      } else {
        w.putBool(false);
      }
      return w.toBytes();
    }
    throw DirectException(ModStatus.unsupported.code, 'unsupported');
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async {
    throw DirectException(ModStatus.unsupported.code, 'no async');
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) {
    late final StreamController<NvRawHostEvent> ctrl;
    ctrl = StreamController<NvRawHostEvent>(
      onCancel: () {
        cancelCount += 1;
        _subs.remove(ctrl);
      },
    );
    _subs.add(ctrl);
    return ctrl.stream;
  }
}

void main() {
  tearDown(NvServiceRegistry.clear);

  test('DesktopMenuClient in-process and default registry', () {
    NvServiceRegistry.clear();
    final provider = _MemoryDesktopMenuLocal();
    NvServiceRegistry.registerProvider(DesktopMenuDirectConstants.serviceId, provider);

    final client = DesktopMenuClient();
    expect(client.capabilities().hasAppMenuBar, isTrue);
    expect(client.capabilities().hasSystemTray, isTrue);

    final items = [
      const MenuItemSpec(
        id: 1,
        parentId: 0,
        kind: MenuItemKind.submenu,
        role: PredefinedMenuRole.none,
        label: 'File',
        accelerator: '',
        enabled: true,
        checked: false,
        radioGroup: 0,
      ),
      _action(10, 1, 'Save', 'CmdOrCtrl+S'),
    ];
    client.setAppMenu(items);
    client.setWindowMenu(1, items);
    client.updateItem(const MenuItemPatch(itemId: 10, label: 'Save*', enabled: false));
    expect(provider.appMenu[1].label, 'Save*');
    expect(provider.appMenu[1].enabled, isFalse);

    client.showContextMenu(
      ContextMenuRequest(requestId: 7, surfaceId: 1, x: 120, y: 48, items: [items[1]]),
    );
    expect(provider.lastContext?.requestId, 7);

    client.setTrayIcon(
      const TrayIconSpec(
        trayId: 1,
        title: 'NV',
        tooltip: 'NativeView',
        accessibleLabel: 'NativeView',
        iconFrames: [],
        isTemplate: true,
        visible: true,
        menuOnLeftClick: false,
        menuItems: [],
      ),
    );
    client.updateTrayIcon(const TrayIconPatch(trayId: 1, title: 'NV (3)'));
    expect(provider.trays[1]?.title, 'NV (3)');
    expect(client.getTrayAnchorRect(1)?.barEdge, BarEdge.top);
    client.removeTrayIcon(1);
    expect(client.getTrayAnchorRect(1), isNull);
  });

  test('DesktopMenuClient wire transport events: fan-out, pause/resume, cancel, malformed', () async {
    final tx = _WireDesktopMenuTransport();
    final client = DesktopMenuClient.transport(tx);

    client.setTrayIcon(
      const TrayIconSpec(
        trayId: 2,
        title: 'Status',
        tooltip: '',
        accessibleLabel: 'Status',
        iconFrames: [],
        isTemplate: true,
        visible: true,
        menuOnLeftClick: false,
        menuItems: [],
      ),
    );
    expect(client.getTrayAnchorRect(2)?.barEdge, BarEdge.top);
    expect(client.getTrayAnchorRect(99), isNull);

    final actionsA = <int>[];
    final actionsB = <int>[];
    final closed = <int>[];
    final avail = <bool>[];

    final subA = client.menuAction.listen((e) => actionsA.add(e.itemId));
    final subB = client.menuAction.listen((e) => actionsB.add(e.itemId));
    final subC = client.contextMenuClosed.listen((e) => closed.add(e.requestId));
    final subAv = client.trayAvailabilityChanged.listen((e) => avail.add(e.available));

    expect(tx.activeSubscribers, 4);
    subB.pause();

    tx.emitRaw(DesktopMenuDirectConstants.eventMenuAction, Uint8List.fromList([0xFF]));
    tx.emitRaw(
      DesktopMenuDirectConstants.eventMenuAction,
      const DesktopMenuMenuActionEvent(
        source: MenuEventSource.appMenuBar,
        surfaceId: 1,
        itemId: 10,
      ).encodeWire(),
    );
    tx.emitRaw(
      DesktopMenuDirectConstants.eventContextMenuClosed,
      const DesktopMenuContextMenuClosedEvent(requestId: 7).encodeWire(),
    );
    tx.emitRaw(
      DesktopMenuDirectConstants.eventTrayAvailabilityChanged,
      const DesktopMenuTrayAvailabilityChangedEvent(available: true).encodeWire(),
    );
    await Future<void>.delayed(Duration.zero);

    expect(actionsA, [10]);
    expect(actionsB, isEmpty);
    expect(closed, [7]);
    expect(avail, [true]);

    await subA.cancel();
    subB.resume();
    await Future<void>.delayed(Duration.zero);
    expect(actionsB, [10]);

    await subB.cancel();
    await subC.cancel();
    await subAv.cancel();
    expect(tx.activeSubscribers, 0);
    expect(tx.cancelCount, 4);
    await tx.closeAll();
  });

  test('DesktopMenuClient delivers events across live libnv_runtime router transport', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }
    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final transport = session.routerTransport();
    final client = DesktopMenuClient.transport(transport);
    try {
      final seen = <int>[];
      final sub = client.menuAction.listen((e) => seen.add(e.itemId));
      session.pushHostEvent(
        DesktopMenuDirectConstants.serviceId,
        DesktopMenuDirectConstants.eventMenuAction,
        const DesktopMenuMenuActionEvent(
          source: MenuEventSource.appMenuBar,
          surfaceId: 1,
          itemId: 42,
        ).encodeWire(),
      );
      await Future<void>.delayed(Duration.zero);
      expect(seen, [42]);
      await sub.cancel();

      var hits = 0;
      for (var i = 0; i < 40; i++) {
        final s = client.trayAvailabilityChanged.listen((_) => hits += 1);
        session.pushHostEvent(
          DesktopMenuDirectConstants.serviceId,
          DesktopMenuDirectConstants.eventTrayAvailabilityChanged,
          const DesktopMenuTrayAvailabilityChangedEvent(available: true).encodeWire(),
        );
        await Future<void>.delayed(Duration.zero);
        await s.cancel();
      }
      expect(hits, greaterThanOrEqualTo(40));
    } finally {
      transport.dispose();
      session.dispose();
    }
  });
}
