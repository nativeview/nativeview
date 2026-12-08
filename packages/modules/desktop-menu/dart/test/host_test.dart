import 'dart:ffi' as ffi;

import 'package:nativeview_desktop_menu_dart/nativeview_desktop_menu_dart.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

typedef _CapabilitiesDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<NvHybridDesktopMenuCapabilities>,
);
typedef _RemoveTrayIconDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
);
typedef _GetTrayAnchorRectDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
  ffi.Pointer<NvHybridTrayAnchorRect>,
);

final class _FakeDesktopMenuHost implements HybridDesktopMenuHost {
  final List<int> removedTrays = <int>[];
  final Map<int, TrayAnchorRect> anchors = <int, TrayAnchorRect>{
    7: const TrayAnchorRect(
      x: 840.0,
      y: 2.0,
      width: 28.0,
      height: 22.0,
      scaleFactor: 2.0,
      displayId: 3,
      barEdge: BarEdge.top,
      isExact: true,
      reserved0: 0,
      reserved1: 0,
    ),
  };

  @override
  DesktopMenuCapabilities capabilities(NvSurfaceToken surface) =>
      const DesktopMenuCapabilities(
        hasAppMenuBar: true,
        hasWindowMenuBar: false,
        hasNativeContextMenu: true,
        hasSystemTray: true,
        hasTrayTitle: true,
        hasTrayAnchorRect: true,
        hasTraySplitClicks: true,
        reserved: 0,
      );

  @override
  void setAppMenu(NvSurfaceToken surface, List<MenuItemSpec> items) {}

  @override
  void setWindowMenu(NvSurfaceToken surface, int surfaceId, List<MenuItemSpec> items) {}

  @override
  void updateItem(NvSurfaceToken surface, MenuItemPatch patch) {}

  @override
  void showContextMenu(NvSurfaceToken surface, ContextMenuRequest req) {}

  @override
  void setTrayIcon(NvSurfaceToken surface, TrayIconSpec spec) {}

  @override
  void updateTrayIcon(NvSurfaceToken surface, TrayIconPatch patch) {}

  @override
  void removeTrayIcon(NvSurfaceToken surface, int trayId) {
    removedTrays.add(trayId);
    anchors.remove(trayId);
  }

  @override
  TrayAnchorRect? getTrayAnchorRect(NvSurfaceToken surface, int trayId) => anchors[trayId];
}

void main() {
  test('DesktopMenuHostRegistration binds vtable, invokes C thunks, and closes cleanly', () {
    final host = _FakeDesktopMenuHost();
    final reg = DesktopMenuHostRegistration(host);
    addTearDown(reg.close);

    final ops = reg.opsPointer;
    expect(ops.ref.header.interfaceId, DesktopMenuHostRegistration.serviceId);
    expect(ops.ref.header.abiVersion, nvDirectAbiVersion);

    final surface = nvSurfaceToken(surfaceId: 1, reloadGen: 1);

    // Capabilities C-ABI struct out-param round-trip.
    final capsPtr = NativeHeap.zeroed<NvHybridDesktopMenuCapabilities>(
      ffi.sizeOf<NvHybridDesktopMenuCapabilities>(),
    );
    addTearDown(() => NativeHeap.free(capsPtr));
    final capsFn = ops.ref.capabilities.asFunction<_CapabilitiesDart>();
    expect(capsFn(ops.ref.hostCtx, surface, capsPtr), ModStatus.ok.code);
    final caps = capsPtr.ref.toDart();
    expect(caps.hasAppMenuBar, isTrue);
    expect(caps.hasSystemTray, isTrue);
    expect(caps.hasTraySplitClicks, isTrue);

    // Optional TrayAnchorRect out-param: present for tray 7, notFound after removeTrayIcon(7).
    final anchorPtr = NativeHeap.zeroed<NvHybridTrayAnchorRect>(
      ffi.sizeOf<NvHybridTrayAnchorRect>(),
    );
    addTearDown(() => NativeHeap.free(anchorPtr));
    final getAnchorFn = ops.ref.getTrayAnchorRect.asFunction<_GetTrayAnchorRectDart>();
    expect(getAnchorFn(ops.ref.hostCtx, surface, 7, anchorPtr), ModStatus.ok.code);
    final rect = anchorPtr.ref.toDart();
    expect(rect.x, closeTo(840.0, 1e-6));
    expect(rect.barEdge, BarEdge.top);

    final removeFn = ops.ref.removeTrayIcon.asFunction<_RemoveTrayIconDart>();
    expect(removeFn(ops.ref.hostCtx, surface, 7), ModStatus.ok.code);
    expect(host.removedTrays, <int>[7]);

    expect(getAnchorFn(ops.ref.hostCtx, surface, 7, anchorPtr), ModStatus.okNone.code);

    reg.close();
    expect(reg.isClosed, isTrue);
  });
}
