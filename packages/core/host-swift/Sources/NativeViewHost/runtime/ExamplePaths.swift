import Foundation

/// Filesystem helpers shared by standalone Swift module examples.
public enum NvExamplePaths {
    /// Walks upward from the current working directory until a directory containing `Cargo.lock` is found.
    public static func findRepoRoot() -> URL? {
        var cur = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
        while cur.path != "/" {
            if FileManager.default.fileExists(atPath: cur.appendingPathComponent("Cargo.lock").path) {
                return cur
            }
            cur.deleteLastPathComponent()
        }
        return nil
    }
}
