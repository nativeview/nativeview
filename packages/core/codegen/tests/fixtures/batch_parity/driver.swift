
import Foundation
import NativeViewHost

func hex(_ b: [UInt8]) -> String {
    b.map { String(format: "%02x", $0) }.joined()
}

final class Vault: HybridNoteVaultHost, @unchecked Sendable {
    var m: [String: String] = [:]
    func putNote(surface: NvSurfaceToken, key: String, body: String) throws { m[key] = body }
    func getNote(surface: NvSurfaceToken, key: String) throws -> String? { m[key] }
    func deleteNote(surface: NvSurfaceToken, key: String) throws -> Bool { m.removeValue(forKey: key) != nil }
    func echoRecord(surface: NvSurfaceToken, rec: BatchRecord) throws -> BatchRecord { rec }
    func flushSync(surface: NvSurfaceToken) throws {}
    func syncRemote(surface: NvSurfaceToken, requestId: UInt64, token: String, completion: @escaping @Sendable (Result<UInt32, DirectError>) -> Void) {
        completion(.success(0))
    }
}

var mb = DesktopMenuBatch()
mb.createSubmenu(parentId: 0, submenuId: 10, title: "File")
mb.addItem(menuId: 10, itemId: 11, kind: .checkable, label: "Save ✓")
mb.setItemChecked(itemId: 11, checked: true)
mb.setRect(menuId: 10, rect: MenuRect(bounds: [1.0, 2.5, 100.0, 200.0], flags: 7))

let rec = BatchRecord(label: "rec", tags: [10, 20, 30], note: "hi 🌍", magic: [1, 2, 3, 4])
var vb = NoteVaultBatch()
vb.putNote(key: "k1", body: "val1")
_ = vb.getNote(key: "k1")
_ = vb.deleteNote(key: "missing")
_ = vb.echoRecord(rec: rec)

var kb = BatchKvBatch()
kb.put(key: "a", value: [0xDE, 0xAD])
_ = kb.get(key: "a")
_ = kb.incCounter(delta: 5)
_ = kb.sumVec(xs: [1, 2, 3], fixed: [10, 20, 30, 40])
_ = kb.echoRecord(rec: rec)

let vault = Vault()
let rep = try vault.executeBatch(surface: NvSurfaceToken(surface_id: 0, reload_gen: 0), cmds: try vb.batchBytes())

print("MENU_REQ=\(hex(try mb.batchBytes()))")
print("VAULT_REQ=\(hex(try vb.batchBytes()))")
print("KV_REQ=\(hex(try kb.batchBytes()))")
print("VAULT_REP=\(hex(rep))")
