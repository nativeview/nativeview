import 'dart:async';
import 'dart:io';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_router_dart/ffi.dart';
import 'package:test/test.dart';

String? _findRepoRoot() {
  final envRoot = Platform.environment['NV_REPO_ROOT'];
  if (envRoot != null && envRoot.isNotEmpty && File('$envRoot/Cargo.lock').existsSync()) {
    return envRoot;
  }
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) {
      return dir.path;
    }
  }
  return null;
}

String _dylibName(String stem) =>
    Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';

const _patterns = <RoutePattern>[
  RoutePattern(name: 'home', pattern: '/', title: 'Home'),
  RoutePattern(name: 'login', pattern: '/login', title: 'Sign In'),
  RoutePattern(name: 'admin', pattern: '/admin/*section', title: 'Admin'),
  RoutePattern(name: 'issue', pattern: '/issues/:id', title: 'Issue'),
  RoutePattern(name: 'settings', pattern: '/settings', title: 'Settings'),
];

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_ROUTER_LIB'] ??
      Platform.environment['NV_ROUTER_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_router')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'RouterClient executes live Rust DirectRouterEngine with declarative guards, deep links, NavPacket, retained replay, fan-out, and stress',
    () async {
      final api = RuntimeApi.open(rtPath!);
      final routerMod = RouterModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final routerTx = NvRuntimeRouterTransport(api, session.rawHandle);
      final client = RouterClient.transport(routerTx);

      try {
        final r = client.createRouter(_patterns, '/');
        expect(client.liveRouterCount(), 1);
        expect(client.canGoBack(r), isFalse);

        // 1. Retained replay + fan-out + early cancel.
        final ev1 = <RouterRouteChangedEvent>[];
        final ev2 = <RouterRouteChangedEvent>[];
        final gotTwo = Completer<void>();
        final gotOne = Completer<void>();
        late final StreamSubscription<RouterRouteChangedEvent> sub1;
        late final StreamSubscription<RouterRouteChangedEvent> sub2;
        sub1 = client.routeChanged.listen((e) {
          ev1.add(e);
          if (ev1.length == 2 && !gotTwo.isCompleted) gotTwo.complete();
        });
        sub2 = client.routeChanged.listen((e) {
          ev2.add(e);
          if (!gotOne.isCompleted) {
            gotOne.complete();
            unawaited(sub2.cancel());
          }
        });

        final snap = client.push(r, '/issues/42?tab=comments#top');
        expect(snap.patternName, 'issue');
        expect(snap.params.first.value, '42');
        expect(snap.fragment, 'top');
        expect(snap.canGoBack, isTrue);

        await gotTwo.future.timeout(const Duration(seconds: 5));
        await gotOne.future.timeout(const Duration(seconds: 5));
        await sub1.cancel();
        expect(ev2.length, 1);

        // 2. EXT-6 declarative guards + pre-check.
        client.setGuardRules(r, const <GuardRule>[
          GuardRule(
            matchPattern: 'admin',
            matchPathPrefix: '',
            action: GuardRuleAction.redirect,
            redirectUri: '/login',
          ),
          GuardRule(
            matchPattern: 'settings',
            matchPathPrefix: '',
            action: GuardRuleAction.block,
            redirectUri: '',
          ),
        ]);
        final chk = client.checkNavigation(r, '/admin/users');
        expect(chk.decision, GuardRuleAction.redirect);
        expect(chk.resolvedUri, '/login');

        final redir = client.push(r, '/admin/users');
        expect(redir.uri, '/login');
        expect(() => client.push(r, '/settings'), throwsA(isA<DirectException>()));

        // 3. Modals, deep links, NavPacket.
        final modal = client.openModal(r, '/login');
        expect(modal.activeModalUri, '/login');
        expect(client.dismissModal(r).activeModalUri, isNull);

        const dlCfg = DeepLinkConfig(
          schemes: <String>['nv'],
          schemeHosts: <String>['app'],
          universalHosts: <String>['app.example.com'],
          allowHttp: false,
          allowWebPaths: true,
          basePrefix: '/v1',
          requireBasePrefix: false,
        );
        final ext = client.extractDeepLink(dlCfg, 'https://app.example.com/v1/issues/77?sort=asc');
        expect(ext.path, '/issues/77');
        expect(ext.origin, DeepLinkOriginKind.universalLink);

        const pkt = NavPacket(
          action: NavigationAction.push,
          canGoBack: true,
          canGoForward: false,
          isModal: false,
          stackDepth: 3,
          activeTabIndex: 0,
          uri: '/issues/77',
          tabId: 'main',
        );
        final dec = client.decodeNavPacket(client.encodeNavPacket(pkt));
        expect(dec.action, pkt.action);
        expect(dec.canGoBack, pkt.canGoBack);
        expect(dec.canGoForward, pkt.canGoForward);
        expect(dec.isModal, pkt.isModal);
        expect(dec.stackDepth, pkt.stackDepth);
        expect(dec.activeTabIndex, pkt.activeTabIndex);
        expect(dec.uri, pkt.uri);
        expect(dec.tabId, pkt.tabId);

        // 4. Stress burst: 25 rapid replace transitions.
        var burstCount = 0;
        final burstDone = Completer<void>();
        final burstSub = client.routeChanged.listen((_) {
          burstCount += 1;
          if (burstCount >= 25 && !burstDone.isCompleted) burstDone.complete();
        });
        for (var i = 0; i < 25; i++) {
          client.replace(r, '/issues/${100 + i}');
        }
        await burstDone.future.timeout(const Duration(seconds: 5));
        await burstSub.cancel();

        // 5. Close + double-close + use-after-close.
        r.close();
        expect(client.liveRouterCount(), 0);
        expect(() => r.close(), throwsA(isA<DirectException>()));
        expect(() => client.current(r), throwsA(isA<DirectException>()));
      } finally {
        routerTx.dispose();
        routerMod.unregister();
        session.dispose();
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build router` to run live libnv_runtime RouterClient test',
  );
}
