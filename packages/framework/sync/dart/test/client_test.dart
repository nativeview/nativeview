import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_sync_dart/ffi.dart';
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

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_SYNC_LIB'] ??
      Platform.environment['NV_SYNC_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_sync')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'SyncClient executes live Rust DirectSyncEngine over NvRuntimeRouterTransport with SyncValue, handles, and push event fan-out/unsubscribe/stress',
    () async {
      final api = RuntimeApi.open(rtPath!);
      final syncMod = SyncModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final client = SyncClient.transport(router);

      try {
        // 1. Fan-out to two docChanged Stream subscribers + early cancel.
        final ev1 = <SyncDocChangedEvent>[];
        final ev2 = <SyncDocChangedEvent>[];
        final gotFirstTwo = Completer<void>();
        final gotSub2 = Completer<void>();

        late final StreamSubscription<SyncDocChangedEvent> sub1;
        late final StreamSubscription<SyncDocChangedEvent> sub2;
        sub1 = client.docChanged.listen((e) {
          ev1.add(e);
          if (ev1.length == 2 && !gotFirstTwo.isCompleted) {
            gotFirstTwo.complete();
          }
        });
        sub2 = client.docChanged.listen((e) {
          ev2.add(e);
          if (!gotSub2.isCompleted) {
            gotSub2.complete();
            unawaited(sub2.cancel());
          }
        });

        final alice = client.createRoom('design-review');
        final bob = client.createRoom('design-review');
        expect(client.liveRoomCount(), 2);
        expect(client.status(alice), RoomStatus.offline);

        // 2. EXT-5 SyncValue sealed class: all 7 variants round-trip.
        final variants = <(String, SyncValue)>[
          ('v.null', const SyncValueNull()),
          ('v.bool', const SyncValueBool(true)),
          ('v.u32', const SyncValueUint32(42)),
          ('v.u64', const SyncValueUint64(9000000000)),
          ('v.i64', const SyncValueInt64(-12345)),
          ('v.text', const SyncValueText('Launch Plan')),
          ('v.bytes', SyncValueBytes(Uint8List.fromList(const <int>[0xde, 0xad, 0xbe, 0xef]))),
        ];
        for (var i = 0; i < variants.length; i++) {
          final (k, v) = variants[i];
          final op = client.setLww(alice, k, v, 1000 + i);
          expect(op.peerId, client.peerId(alice));
          expect(client.getLww(alice, k), v);
        }

        await gotFirstTwo.future.timeout(const Duration(seconds: 5));
        await gotSub2.future.timeout(const Duration(seconds: 5));
        await sub1.cancel();
        expect(ev1.length, greaterThanOrEqualTo(2));
        expect(ev2.length, 1);

        // 3. RGA list + PN-Counter + snapshot convergence.
        final item1 = client.listPush(alice, 'tasks', const SyncValueText('Ship SDK'));
        client.listPush(alice, 'tasks', const SyncValueText('Write docs'));
        client.listDelete(alice, 'tasks', item1);
        final items = client.listRead(alice, 'tasks');
        expect(items.length, 1);
        expect(items[0].value, const SyncValueText('Write docs'));

        client.counterIncrement(alice, 'likes', 10);
        client.counterDecrement(alice, 'likes', 3);
        expect(client.counterValue(alice, 'likes'), 7);

        final snap = client.exportSnapshot(alice);
        client.ingestSyncFrame(bob, snap, 2000);
        expect(client.getLww(bob, 'v.text'), const SyncValueText('Launch Plan'));
        expect(client.counterValue(bob, 'likes'), 7);

        // 3b. Collaborative text: edits, marks, range diffs, anchors, undo/redo, convergence.
        final rev1 = client.textEdit(
          alice,
          'notes.body',
          const [SyncTextOpInsert(at: 0, text: 'hello world')],
          false,
          2100,
        );
        expect(client.textRead(alice, 'notes.body'), 'hello world');
        final anchor = client.textAnchor(alice, 'notes.body', 6, SyncAnchorBias.after);
        client.textEdit(
          alice,
          'notes.body',
          const [
            SyncTextOpInsert(at: 0, text: 'say '),
            SyncTextOpMark(
              start: 4,
              end: 9,
              kind: 1,
              expand: SyncMarkExpand.after,
              value: SyncValueBool(true),
            ),
          ],
          false,
          2110,
        );
        expect(client.textRead(alice, 'notes.body'), 'say hello world');
        final resolved = client.textResolveAnchor(alice, 'notes.body', anchor);
        expect(resolved, isNotNull);
        expect((resolved!.offset, resolved.gone), (10, false));
        final marks = client.textMarks(alice, 'notes.body', 0, 15);
        expect(marks.length, 1);
        expect(marks[0].expand, SyncMarkExpand.after);
        final tdelta = client.textChangesSince(alice, 'notes.body', rev1);
        expect(tdelta.changes.length, greaterThanOrEqualTo(2));
        expect(client.textCanUndo(alice), isTrue);
        expect(client.textUndo(alice, 2120), isTrue);
        expect(client.textRead(alice, 'notes.body'), 'hello world');
        expect(client.textCanRedo(alice), isTrue);
        expect(client.textRedo(alice, 2130), isTrue);
        expect(client.textRead(alice, 'notes.body'), 'say hello world');
        client.ingestSyncFrame(bob, client.exportSnapshot(alice), 2140);
        expect(client.textRead(bob, 'notes.body'), 'say hello world');

        // 4. Presence push event + 30-update stress burst.
        final presenceFuture = client.presenceChanged.first.timeout(const Duration(seconds: 5));
        var outboundCount = 0;
        final burstDone = Completer<void>();
        final outSub = client.outboundReady.listen((e) {
          if (e.isPresence) {
            outboundCount += 1;
            if (outboundCount >= 30 && !burstDone.isCompleted) {
              burstDone.complete();
            }
          }
        });

        final meta = Uint8List.fromList(utf8.encode('alice'));
        client.setPresenceMeta(alice, meta);
        for (var k = 0; k < 30; k++) {
          client.setCursor(alice, 10.0 + k, 20.0 + k);
        }
        await burstDone.future.timeout(const Duration(seconds: 5));
        await outSub.cancel();
        expect(outboundCount, greaterThanOrEqualTo(30));

        final pframe = client.pollPresenceFrame(alice, 3000);
        expect(pframe, isNotNull);
        expect(client.ingestPresenceFrame(bob, pframe!, 3010), 1);
        final presEv = await presenceFuture;
        expect(presEv.peers.length, 1);
        expect(presEv.peers[0].meta, meta);
        expect(client.peers(bob).length, 1);

        // A refused join is reported. Header and refusal keep their layout in every version: the
        // header of the join with operation 7, no operation id, one id, reason, reserved, detail.
        client.connect(alice);
        expect(client.status(alice), RoomStatus.connecting);
        final join = client.popSyncOutbound(alice)!;
        final refusal = Uint8List(38)..setAll(0, join.sublist(0, 12));
        refusal[1] = 7;
        refusal[28] = 1;
        refusal[32] = 8;
        client.ingestSyncFrame(alice, refusal, 3020);
        expect(client.status(alice), RoomStatus.refused);
        expect(client.refusal(alice)?.reason, RefusalReason.unsupportedVersion);
        expect(client.access(alice), RoomAccess.readWrite);

        // The room says that peer 2 is "Ann", with id "a": operation 8, then the update.
        expect(client.person(alice, 2), isNull);
        final people = Uint8List.fromList([
          ...join.sublist(0, 12),
          0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0,
          97, 3, 0, 0, 0, 65, 110, 110, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0,
          0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ]);
        people[1] = 8;
        client.ingestSyncFrame(alice, people, 3030);
        final ann = client.person(alice, 2)!;
        expect((ann.id, ann.name, ann.image), ('a', 'Ann', null));

        // 5. EXT-4 explicit close, double-close, use-after-close.
        alice.close();
        bob.close();
        expect(client.liveRoomCount(), 0);
        expect(() => alice.close(), throwsA(isA<DirectException>()));
        expect(() => client.status(alice), throwsA(isA<DirectException>()));

        // 6. Malformed wire rejected.
        expect(
          () => SyncValue.decodeWire(WireReader(Uint8List.fromList(const <int>[0xFF]))),
          throwsA(anything),
        );
      } finally {
        router.dispose();
        syncMod.unregister();
        session.dispose();
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build sync` to run live libnv_runtime SyncClient test',
  );
}
