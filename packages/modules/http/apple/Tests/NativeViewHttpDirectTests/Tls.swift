import Foundation
import NativeViewHost
@testable import NativeViewHttpDirect
import XCTest

/// Handshakes with a real TLS server, `openssl s_server`.
final class TlsTests: XCTestCase {
    private static let directory = FileManager.default.temporaryDirectory.appendingPathComponent("nv-http-tls-\(UUID().uuidString)")
    private var servers: [Process] = []

    override class func setUp() {
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let script = """
        set -e
        printf 'subjectAltName=DNS:localhost\\nextendedKeyUsage=serverAuth\\n' > server.ext
        printf 'extendedKeyUsage=clientAuth\\n' > client.ext
        openssl ecparam -name prime256v1 -genkey -noout -out ca.key
        openssl req -new -x509 -key ca.key -out ca.pem -days 2 -subj "/CN=NativeView Test CA"
        openssl ecparam -name prime256v1 -genkey -noout -out server.key
        openssl req -new -key server.key -out server.csr -subj "/CN=localhost"
        openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out server.pem -days 2 -extfile server.ext
        openssl x509 -in server.pem -pubkey -noout | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary > server.pin
        openssl ecparam -name secp384r1 -genkey -noout -out ec-sec1.key
        openssl pkcs8 -topk8 -nocrypt -in ec-sec1.key -out ec.key
        openssl genrsa -out rsa-pkcs1.key 2048
        openssl pkcs8 -topk8 -nocrypt -in rsa-pkcs1.key -out rsa.key
        openssl pkcs8 -topk8 -in rsa.key -passout pass:x -out encrypted.key
        for name in ec rsa; do
          openssl req -new -key $name.key -out $name.csr -subj "/CN=$name client"
          openssl x509 -req -in $name.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out $name.pem -days 2 -extfile client.ext
        done
        """
        let shell = Process()
        shell.executableURL = URL(fileURLWithPath: "/bin/sh")
        shell.arguments = ["-c", script]
        shell.currentDirectoryURL = directory
        (shell.standardOutput, shell.standardError) = (FileHandle.nullDevice, FileHandle.nullDevice)
        try? shell.run()
        shell.waitUntilExit()
    }

    override class func tearDown() { try? FileManager.default.removeItem(at: directory) }
    override func tearDown() { servers.forEach { $0.terminate() } }

    private func file(_ name: String) throws -> [UInt8] {
        Array(try Data(contentsOf: Self.directory.appendingPathComponent(name)))
    }

    /// What the servers have printed; without `-www` that includes every request.
    private let output = NvLockedState("")

    private func serve(_ options: String...) async throws -> String {
        for _ in 0..<5 {
            let port = Int.random(in: 20_000...48_000)
            let server = Process()
            server.executableURL = URL(fileURLWithPath: "/usr/bin/openssl")
            server.arguments = ["s_server", "-accept", "\(port)", "-cert", "server.pem", "-key", "server.key"] + options
            server.currentDirectoryURL = Self.directory
            let pipe = Pipe()
            (server.standardOutput, server.standardError) = (pipe, FileHandle.nullDevice)
            // `s_server` ends when its input does.
            server.standardInput = Pipe()
            output.value = ""
            pipe.fileHandleForReading.readabilityHandler = { [output] handle in
                let text = String(decoding: handle.availableData, as: UTF8.self)
                if text.isEmpty { handle.readabilityHandler = nil }
                output.withLock { $0 += text }
            }
            try server.run()
            servers.append(server)
            // It says so once it listens.
            let isListening = try await eventually { () -> Bool? in
                output.value.contains("ACCEPT") ? true : server.isRunning ? nil : false
            }
            if isListening { return "https://localhost:\(port)/" }
        }
        throw XCTSkip("openssl s_server does not start")
    }

    private func config(_ change: (inout HttpTlsConfig) -> Void) -> HttpSessionConfig {
        var config = SessionConfigBuilder.defaultSessionConfig()
        config.proxy = .direct
        change(&config.tls)
        return config
    }

    /// Several at once, because they may share a connection.
    private func get(_ url: String, _ change: (inout HttpTlsConfig) -> Void) async throws -> Set<ModStatus> {
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)
        let session = try client.createSession(config(change))
        return await withTaskGroup(of: ModStatus.self) { group in
            for _ in 0..<3 {
                group.addTask {
                    do {
                        let request = HttpRequest(url: url, timeoutMs: 8_000)
                        return try await client.sendWithSession(sessionId: session, req: request).status == 200 ? .ok : .internalError
                    } catch {
                        return (error as? DirectError).map { ModStatus.fromCode($0.statusCode) } ?? .internalError
                    }
                }
            }
            return await group.reduce(into: []) { $0.insert($1) }
        }
    }

    func testBackgroundTransfersCheckCertificatesToo() async throws {
        let url = try await serve("-www")
        let bench = try TransferBench()
        defer { bench.close() }
        for (digest, state) in [(try file("server.pin"), HttpTransferState.completed), ([UInt8](repeating: 1, count: 32), .failed)] {
            var config = config {
                ($0.extraCaPem, $0.spkiSha256Pins) = (
                    [(try? file("ca.pem")) ?? []], [HttpHostPin(host: "localhost", spkiSha256Pins: [digest])]
                )
            }
            config.cookies.mode = .disabled
            config.backgroundSessionId = "com.nativeview.http.test.\(UUID().uuidString)"
            let session = try bench.client.createSession(config)
            for mode in [HttpTransferMode.foreground, .background(BackgroundTransferOptions())] {
                let id = try bench.client.startDownload(
                    sessionId: session, req: DownloadRequest(url: url, destPath: bench.file("page"), mode: mode)
                )
                let end = try await bench.end(id)
                XCTAssertEqual(end.state, state, "\(mode) \(end.errorMessage ?? "")")
            }
            try bench.client.closeSession(session)
        }
    }

    func testCertificatesPinsAndAuthorities() async throws {
        let url = try await serve("-www")
        let authority = try file("ca.pem")
        let pin = try file("server.pin")
        let untrusted = try await get(url) { _ in }
        XCTAssertEqual(untrusted, [.ioError])
        let trusted = try await get(url) { $0.extraCaPem = [authority] }
        XCTAssertEqual(trusted, [.ok])
        let pinned = try await get(url) {
            ($0.extraCaPem, $0.spkiSha256Pins) = ([authority], [HttpHostPin(host: "LOCALHOST.", spkiSha256Pins: [pin])])
        }
        XCTAssertEqual(pinned, [.ok])
        let wrong = try await get(url) {
            ($0.extraCaPem, $0.spkiSha256Pins) = (
                [authority], [HttpHostPin(host: "localhost", spkiSha256Pins: [[UInt8](repeating: 1, count: 32)])]
            )
        }
        XCTAssertEqual(wrong, [.ioError])
    }

    func testAnUntrustedServerReceivesNoRequest() async throws {
        let url = try await serve() + "private"
        let authority = try file("ca.pem")
        for digest in [try file("server.pin"), [UInt8](repeating: 1, count: 32)] {
            let engine = AppleUrlSessionEngine()
            defer { engine.shutdown() }
            let client = HttpClient(transport: engine)
            let session = try client.createSession(config {
                ($0.extraCaPem, $0.spkiSha256Pins) = ([authority], [HttpHostPin(host: "localhost", spkiSha256Pins: [digest])])
            })
            output.value = ""
            let isTrusted = digest != [UInt8](repeating: 1, count: 32)
            // The server only listens, so a trusted one lets the request run into its limit.
            _ = try? await client.sendWithSession(sessionId: session, req: HttpRequest(url: url, timeoutMs: 1_500))
            XCTAssertEqual(output.value.contains("GET /private"), isTrusted)
        }
    }

    func testClientCertificatesFromPem() async throws {
        let url = try await serve("-www", "-Verify", "2", "-CAfile", "ca.pem", "-verify_return_error")
        let authority = try file("ca.pem")
        let none = try await get(url) { $0.extraCaPem = [authority] }
        XCTAssertEqual(none, [.ioError])
        for (certificate, key) in [("ec", "ec"), ("ec", "ec-sec1"), ("rsa", "rsa"), ("rsa", "rsa-pkcs1")] {
            let identity = HttpClientIdentity.pem(certPem: try file("\(certificate).pem"), keyPem: try file("\(key).key"))
            let status = try await get(url) { ($0.extraCaPem, $0.clientIdentity) = ([authority], identity) }
            XCTAssertEqual(status, [.ok], key)
        }
        for (certificate, key) in [("ec", "rsa"), ("rsa", "encrypted"), ("ec", "server")] {
            let identity = HttpClientIdentity.pem(certPem: try file("\(certificate).pem"), keyPem: try file("\(key).key"))
            XCTAssertNil(AppleTlsTrust.loadClientCredential(from: identity), "\(certificate) with \(key)")
        }
    }
}
