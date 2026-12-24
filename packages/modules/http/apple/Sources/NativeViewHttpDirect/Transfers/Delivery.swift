import CryptoKit
import Foundation

/// Puts a complete download in its place in two steps: `stage` takes the file from the system, and
/// `move` renames it. The record written in between tells the next run how far this one got.
internal struct Delivery {
    struct Refusal: Error { let message: String }

    private static let occupied = Refusal(message: "destination file already exists")

    let dest: String
    let key: String
    let exclusive: Bool

    /// Next to the destination, because a rename cannot cross file systems.
    private var staged: String { "\(dest).nvpart.\(key)" }

    /// Verifies the file at `location` and takes it over. Returns its size.
    func stage(_ location: URL, sha256: Data?) throws -> UInt64 {
        if exclusive, FileManager.default.fileExists(atPath: dest) { throw Self.occupied }
        do {
            if let sha256, try Self.sha256(of: location) != sha256 {
                throw Refusal(message: "download SHA-256 integrity mismatch")
            }
            let target = URL(fileURLWithPath: staged)
            try FileManager.default.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
            discard()
            try FileManager.default.moveItem(at: location, to: target)
            try target.synchronize()
            return size(of: staged) ?? 0
        } catch let refusal as Refusal {
            throw refusal
        } catch {
            discard()
            throw Refusal(message: "failed to store the downloaded file: \(error.localizedDescription)")
        }
    }

    func move() throws {
        var isDirectory: ObjCBool = false
        // Renaming a file onto an empty directory fails with a message about the wrong one.
        if FileManager.default.fileExists(atPath: dest, isDirectory: &isDirectory), isDirectory.boolValue {
            throw Refusal(message: "the destination is a directory")
        }
        var result = exclusive ? renamex_np(staged, dest, UInt32(RENAME_EXCL)) : rename(staged, dest)
        if result != 0, exclusive, errno == ENOTSUP {
            // File systems without an exclusive rename: a link cannot replace a file either.
            result = link(staged, dest)
            if result == 0 { unlink(staged) }
        }
        guard result == 0 else {
            throw errno == EEXIST ? Self.occupied
                : Refusal(message: "failed finalizing download file: \(String(cString: strerror(errno)))")
        }
    }

    /// Ends the move of a file of `bytes` that an earlier run began. False when the file is lost.
    func recover(bytes: UInt64) throws -> Bool {
        if let ours = number(of: staged), ours == number(of: dest) {
            // Linked under both names.
            discard()
            return true
        }
        if size(of: staged) == bytes {
            try move()
            return true
        }
        return size(of: staged) == nil && size(of: dest) == bytes
    }

    func discard() {
        unlink(staged)
    }

    private func size(of path: String) -> UInt64? { attribute(.size, of: path) }

    private func number(of path: String) -> UInt64? { attribute(.systemFileNumber, of: path) }

    private func attribute(_ name: FileAttributeKey, of path: String) -> UInt64? {
        (try? FileManager.default.attributesOfItem(atPath: path)[name] as? NSNumber)?.uint64Value
    }

    private static func sha256(of file: URL) throws -> Data {
        let handle = try FileHandle(forReadingFrom: file)
        defer { try? handle.close() }
        var hasher = SHA256()
        while try autoreleasepool(invoking: {
            guard let chunk = try handle.read(upToCount: 256 * 1024), !chunk.isEmpty else { return false }
            hasher.update(data: chunk)
            return true
        }) {}
        return Data(hasher.finalize())
    }
}
