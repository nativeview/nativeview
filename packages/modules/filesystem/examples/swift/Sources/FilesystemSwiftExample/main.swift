import Foundation
import NativeViewFilesystemApple
import NativeViewHost

func runQuickstart() throws -> String {
    // #region quickstart
    let fs = FilesystemClient()
    let docs = try fs.standardPath(.documents)
    // #endregion quickstart
    return docs
}

let host = AppleFilesystemHost()
NvServiceRegistry.shared.registerProvider(host, for: FilesystemDirectConstants.serviceId)
defer { NvServiceRegistry.shared.unregisterProvider(for: FilesystemDirectConstants.serviceId) }

let docs = try runQuickstart()
precondition(!docs.isEmpty)
print("Swift FilesystemClient example passed: \(docs)")
