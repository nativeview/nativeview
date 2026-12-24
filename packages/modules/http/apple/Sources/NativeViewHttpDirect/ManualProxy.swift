import Foundation
import NativeViewHost

/// A proxy given by address, in the terms of `URLSessionConfiguration.connectionProxyDictionary`.
struct ManualProxy: Equatable {
    let host: String
    let port: Int
    let isSocks: Bool
    let user: String?
    let password: String

    init?(_ config: HttpProxyConfig) throws {
        guard case .manual(let address, let username, let secret, _) = config else { return nil }
        guard let parts = URLComponents(string: address.contains("://") ? address : "http://\(address)"),
              let host = parts.host, !host.isEmpty
        else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        switch parts.scheme?.lowercased() {
        case "http": isSocks = false
        case "socks", "socks5", "socks5h": isSocks = true
        // `URLSession` cannot encrypt the connection to a proxy.
        default: throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        self.host = host
        port = parts.port ?? (isSocks ? 1080 : 80)
        user = username ?? parts.user
        password = (username == nil ? parts.password : secret) ?? ""
    }

    static let loopback = ["localhost", "*.localhost", "127.0.0.0/8", "::1"]

    /// Settings that ignore the proxies of the system.
    static var direct: [AnyHashable: Any] { [
        "HTTPEnable": 0, "HTTPSEnable": 0, "SOCKSEnable": 0,
        "ProxyAutoConfigEnable": 0, "ProxyAutoDiscoveryEnable": 0,
    ] }

    /// Settings for this proxy; loopback hosts are never proxied.
    func settings(bypassing hosts: [String]) throws -> [AnyHashable: Any] {
        // The system does not know a wildcard for every host.
        if hosts.contains(where: { $0.trimmingCharacters(in: .whitespaces) == "*" }) { return Self.direct }
        var settings: [AnyHashable: Any] = ["ExceptionsList": try Self.loopback + hosts.flatMap(Self.exceptions)]
        for kind in isSocks ? ["SOCKS"] : ["HTTP", "HTTPS"] {
            settings["\(kind)Enable"] = 1
            settings["\(kind)Proxy"] = host
            settings["\(kind)Port"] = port
        }
        return settings
    }

    /// A domain also stands for everything below it.
    static func exceptions(for entry: String) throws -> [String] {
        let name = entry.trimmingCharacters(in: .whitespaces)
        if name.isEmpty { return [] }
        if name.contains("/") { return [name] }
        if name.filter({ $0 == ":" }).count > 1 || name.allSatisfy({ $0.isNumber || $0 == "." }) {
            return [name.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))]
        }
        guard !name.contains(":") else {
            // Exceptions of the system apply to every port.
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let domain = name.trimmingCharacters(in: CharacterSet(charactersIn: "*."))
        return [domain, "*.\(domain)"]
    }
}
