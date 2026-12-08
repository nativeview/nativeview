import CNvAbi
import Foundation
import NativeViewFilesystemApple
import NativeViewHost
import ShowcaseKit
import XCTest

@MainActor
final class FilesystemShowcaseControllerTests: XCTestCase {
    func testAppleHostResolvesAllStandardPathsAndCanonicalFilterSanitizer() throws {
        let sandbox = try SandboxWorkspace(prefix: "nv-fs-test-std")
        defer { sandbox.cleanup() }

        let appleHost = AppleFilesystemHost()
        let controller = FilesystemShowcaseController(
            host: appleHost,
            mode: .appleHost,
            appleHost: appleHost,
            sandbox: sandbox
        )

        controller.queryAllStandardPaths()
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.standardPaths.count, allStandardPathKinds.count)
        for kind in allStandardPathKinds {
            let path = try XCTUnwrap(controller.standardPaths[kind], "Missing path for \(kind)")
            XCTAssertTrue(path.hasPrefix("/"), "Expected absolute path for \(kind), got \(path)")
            XCTAssertFalse(path.count > 1 && path.hasSuffix("/"), "Trailing slash must be trimmed: \(path)")
        }

        // Canonical C11 sanitizer is reachable through AppleFilesystemHost.sanitizeExtension.
        XCTAssertEqual(AppleFilesystemHost.sanitizeExtension("*.png"), "png")
        XCTAssertEqual(AppleFilesystemHost.sanitizeExtension(".md"), "md")
        XCTAssertNil(AppleFilesystemHost.sanitizeExtension("bad/ext"))
        XCTAssertNil(AppleFilesystemHost.sanitizeExtension("a;b"))
    }

    func testMockPickerFlowsAndCancellationNeverPresentModalPanels() throws {
        let sandbox = try SandboxWorkspace(prefix: "nv-fs-test-pick")
        defer { sandbox.cleanup() }
        try sandbox.seedSamples()

        let mockHost = MockFilesystemHost(
            defaultPickedPaths: [
                "\(sandbox.rootPath)/welcome.txt",
                "\(sandbox.rootPath)/notes/checklist.md",
            ],
            defaultSavedPath: "\(sandbox.rootPath)/exported.txt"
        )
        let controller = FilesystemShowcaseController(
            host: mockHost,
            mode: .mockDriver,
            mockHost: mockHost,
            sandbox: sandbox
        )

        // Single document preset.
        let singlePreset = try XCTUnwrap(PickerPreset.all.first { $0.id == "preset-single-doc" })
        controller.pickFiles(preset: singlePreset)
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.pickedPaths, ["\(sandbox.rootPath)/welcome.txt"])
        XCTAssertEqual(mockHost.lastPickOptions?.allowMultiple, false)
        XCTAssertEqual(mockHost.lastPickOptions?.pickDirectories, false)

        // Multiple images preset.
        let multiPreset = try XCTUnwrap(PickerPreset.all.first { $0.id == "preset-multi-images" })
        controller.pickFiles(preset: multiPreset)
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.pickedPaths.count, 2)
        XCTAssertEqual(mockHost.lastPickOptions?.allowMultiple, true)

        // Directory picker preset.
        controller.pickDirectory()
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.pickedPaths, [sandbox.rootPath])
        XCTAssertEqual(mockHost.lastPickOptions?.pickDirectories, true)

        // Save dialog flow.
        controller.draftSaveName = "report.md"
        controller.saveFile()
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.savedPath, "\(sandbox.rootPath)/report.md")
        XCTAssertEqual(mockHost.lastSaveOptions?.defaultName, "report.md")

        // User-dismissed save dialog returns nil without error.
        mockHost.setSaveHandler { _, _ in .success(nil) }
        controller.saveFile()
        XCTAssertNil(controller.lastError)
        XCTAssertNil(controller.savedPath)

        // Pending async pick cancelled explicitly via cancelPendingDialog().
        mockHost.setPickHandler { _, _ in nil }
        controller.pickFiles(preset: singlePreset)
        let activeId = try XCTUnwrap(controller.pendingRequestId)
        controller.cancelPendingDialog()
        XCTAssertNil(controller.pendingRequestId)
        XCTAssertEqual(mockHost.cancelledRequestIds, [activeId])
        XCTAssertTrue(controller.lastError?.contains("Cancelled") == true)
    }

    func testSandboxCreateWriteReadStatListDeleteAndCleanup() throws {
        let sandbox = try SandboxWorkspace(prefix: "nv-fs-test-io")
        let rootPath = sandbox.rootPath
        defer { sandbox.cleanup() }

        let mockHost = MockFilesystemHost()
        let controller = FilesystemShowcaseController(
            host: mockHost,
            mode: .mockDriver,
            mockHost: mockHost,
            sandbox: sandbox
        )

        controller.writeFile(relativePath: "docs/hello.txt", content: "Hello sandbox!")
        XCTAssertNil(controller.lastError)
        XCTAssertTrue(controller.validationErrors.isEmpty)
        XCTAssertTrue(controller.workspaceEntries.contains { $0.relativePath == "docs/hello.txt" })

        controller.readWorkspaceFile("docs/hello.txt")
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.selectedFileContent, "Hello sandbox!")
        XCTAssertEqual(controller.selectedEntryStat?.sizeBytes, 14)

        controller.createDirectory(relativePath: "exports/v1")
        XCTAssertNil(controller.lastError)
        controller.statWorkspaceEntry("exports/v1")
        XCTAssertEqual(controller.selectedEntryStat?.isDirectory, true)

        controller.deleteWorkspaceEntry("docs/hello.txt")
        XCTAssertNil(controller.lastError)
        XCTAssertFalse(controller.workspaceEntries.contains { $0.relativePath == "docs/hello.txt" })

        controller.resetSandbox()
        XCTAssertNil(controller.lastError)
        XCTAssertTrue(controller.workspaceEntries.contains { $0.relativePath == "welcome.txt" })

        controller.cleanupSandbox()
        XCTAssertFalse(FileManager.default.fileExists(atPath: rootPath))
    }

    func testValidationProbesRejectInvalidInputsWithoutMutatingSandbox() throws {
        let sandbox = try SandboxWorkspace(prefix: "nv-fs-test-val")
        defer { sandbox.cleanup() }
        try sandbox.seedSamples()

        let mockHost = MockFilesystemHost()
        let controller = FilesystemShowcaseController(
            host: mockHost,
            mode: .mockDriver,
            mockHost: mockHost,
            sandbox: sandbox
        )
        controller.refreshWorkspace()
        let initialEntries = controller.workspaceEntries

        for probe in ValidationProbeCase.allCases {
            controller.runValidationProbe(probe)
            XCTAssertFalse(
                controller.validationErrors.isEmpty,
                "Expected validation errors for probe \(probe)"
            )
            XCTAssertTrue(
                controller.lastError?.contains("Invalid Argument") == true,
                "Expected Invalid Argument for probe \(probe), got \(String(describing: controller.lastError))"
            )
        }

        // Sandbox contents remain untouched after all rejected validation probes.
        controller.refreshWorkspace()
        XCTAssertEqual(controller.workspaceEntries, initialEntries)
    }

    func testOwnedSandboxCleansUpOnDeinitWhileExternalSandboxPersists() throws {
        var ownedRootPath: String?
        do {
            let ownedController = FilesystemShowcaseController(mode: .mockDriver)
            ownedRootPath = ownedController.sandbox.rootPath
            XCTAssertTrue(FileManager.default.fileExists(atPath: try XCTUnwrap(ownedRootPath)))
        }
        XCTAssertFalse(FileManager.default.fileExists(atPath: try XCTUnwrap(ownedRootPath)))

        let externalSandbox = try SandboxWorkspace(prefix: "nv-fs-test-external")
        defer { externalSandbox.cleanup() }
        do {
            let externalController = FilesystemShowcaseController(
                mode: .mockDriver,
                sandbox: externalSandbox
            )
            XCTAssertEqual(externalController.sandbox.rootPath, externalSandbox.rootPath)
        }
        XCTAssertTrue(FileManager.default.fileExists(atPath: externalSandbox.rootPath))
    }

    func testConcurrentPickerCancelsPriorRequestAndSandboxRejectsWhitespacePaths() throws {
        let sandbox = try SandboxWorkspace(prefix: "nv-fs-test-edge")
        defer { sandbox.cleanup() }

        // Root URL is symlink-resolved and standardized.
        XCTAssertEqual(
            sandbox.rootURL,
            sandbox.rootURL.resolvingSymlinksInPath().standardizedFileURL
        )

        // Leading/trailing whitespace paths are rejected before disk I/O.
        for badPath in [" welcome.txt", "welcome.txt ", "\nwelcome.txt", "notes/demo.txt\t"] {
            XCTAssertNotNil(validateWorkspaceRelativePath(badPath), "Expected rejection for \(badPath)")
            XCTAssertThrowsError(try sandbox.writeFile(relativePath: badPath, content: "nope"))
        }

        // Concurrent picker invocation cancels the prior in-flight request cleanly.
        let mockHost = MockFilesystemHost()
        mockHost.setPickHandler { _, _ in nil }
        let controller = FilesystemShowcaseController(
            host: mockHost,
            mode: .mockDriver,
            mockHost: mockHost,
            sandbox: sandbox
        )
        let singlePreset = try XCTUnwrap(PickerPreset.all.first)
        controller.pickFiles(preset: singlePreset)
        let firstId = try XCTUnwrap(controller.pendingRequestId)

        controller.pickFiles(preset: singlePreset)
        let secondId = try XCTUnwrap(controller.pendingRequestId)
        XCTAssertNotEqual(firstId, secondId)
        XCTAssertEqual(mockHost.cancelledRequestIds, [firstId])

        controller.cancelPendingDialog()
        XCTAssertEqual(mockHost.cancelledRequestIds, [firstId, secondId])
    }
}
