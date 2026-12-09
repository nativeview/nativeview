
import 'dart:typed_data';
import 'package:nv_batch_six_parity/batch_services_hybrid.generated.dart';
import 'package:nativeview_host/ffi.dart' show NvSurfaceToken, nvSurfaceToken;

String hex(Uint8List b) => b.map((x) => x.toRadixString(16).padLeft(2, '0')).join();

final class _Vault extends HybridNoteVaultHost {
  final Map<String, String> _m = <String, String>{};
  @override
  void putNote(NvSurfaceToken surface, String key, String body) => _m[key] = body;
  @override
  String? getNote(NvSurfaceToken surface, String key) => _m[key];
  @override
  bool deleteNote(NvSurfaceToken surface, String key) => _m.remove(key) != null;
  @override
  BatchRecord echoRecord(NvSurfaceToken surface, BatchRecord rec) => rec;
  @override
  Future<int> syncRemote(NvSurfaceToken surface, String token, {int requestId = 0}) async => 0;
}

void main() {
  final mb = DesktopMenuBatch()
    ..createSubmenu(0, 10, 'File')
    ..addItem(10, 11, MenuItemKind.checkable, 'Save ✓')
    ..setItemChecked(11, true)
    ..setRect(10, const MenuRect(bounds: <double>[1.0, 2.5, 100.0, 200.0], flags: 7));

  const rec = BatchRecord(label: 'rec', tags: <int>[10, 20, 30], note: 'hi 🌍', magic: <int>[1, 2, 3, 4]);
  final vb = NoteVaultBatch();
  vb.putNote('k1', 'val1');
  vb.getNote('k1');
  vb.deleteNote('missing');
  vb.echoRecord(rec);

  final kb = BatchKvBatch();
  kb.put('a', Uint8List.fromList(<int>[0xDE, 0xAD]));
  kb.getValue('a');
  kb.incCounter(5);
  kb.sumVec(<int>[1, 2, 3], <int>[10, 20, 30, 40]);
  kb.echoRecord(rec);

  final rep = _Vault().executeBatch(nvSurfaceToken(), vb.batchBytes());
  print('MENU_REQ=${hex(mb.batchBytes())}');
  print('VAULT_REQ=${hex(vb.batchBytes())}');
  print('KV_REQ=${hex(kb.batchBytes())}');
  print('VAULT_REP=${hex(rep)}');
}
