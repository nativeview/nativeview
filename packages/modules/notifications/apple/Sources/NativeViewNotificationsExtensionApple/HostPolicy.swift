import Darwin
import Foundation

/// Server-side request forgery guard for push-supplied media URLs: only public HTTPS hosts.
///
/// Literal IP hosts in loopback, private, link-local, carrier-grade NAT, unique-local, and
/// unspecified ranges are rejected (including IPv4-mapped IPv6), as are `localhost`, `*.local`,
/// `*.localhost`, `*.internal`, and numeric host spellings that are not dotted quads (`2130706433`,
/// `0x7f.1`). Names are not resolved, so a public name that resolves to a private address is not
/// caught here.
enum NvMediaHostPolicy {
    static func isAllowed(_ url: URL, allowPrivateHosts: Bool) -> Bool {
        guard url.scheme?.lowercased() == "https", var host = url.host?.lowercased(), !host.isEmpty else {
            return false
        }
        if allowPrivateHosts { return true }
        if host.hasPrefix("[") && host.hasSuffix("]") { host = String(host.dropFirst().dropLast()) }
        while host.hasSuffix(".") { host.removeLast() }
        if host.isEmpty || host == "localhost" { return false }
        for suffix in [".localhost", ".local", ".internal"] where host.hasSuffix(suffix) {
            return false
        }
        var v4 = in_addr()
        if inet_pton(AF_INET, host, &v4) == 1 {
            return isPublic(ipv4: UInt32(bigEndian: v4.s_addr))
        }
        var v6 = in6_addr()
        if inet_pton(AF_INET6, host, &v6) == 1 {
            return isPublic(ipv6: withUnsafeBytes(of: &v6) { Array($0) })
        }
        // `inet_pton` rejects legacy spellings that resolvers still accept (`2130706433`, `0x7f.1`,
        // `0177.1`): refuse any host whose labels are all numeric instead of guessing.
        let labels = host.split(separator: ".", omittingEmptySubsequences: false)
        let numeric = labels.allSatisfy { label in
            if label.hasPrefix("0x") { return label.dropFirst(2).allSatisfy(\.isHexDigit) }
            return !label.isEmpty && label.allSatisfy(\.isNumber)
        }
        if numeric { return false }
        return true
    }

    static func isPublic(ipv4 a: UInt32) -> Bool {
        let blocked: [(UInt32, UInt32)] = [
            (0x0000_0000, 8), (0x0A00_0000, 8), (0x7F00_0000, 8), (0xA9FE_0000, 16),
            (0xAC10_0000, 12), (0xC0A8_0000, 16), (0x6440_0000, 10), (0xFFFF_FFFF, 32),
        ]
        return !blocked.contains { net, bits in
            let mask: UInt32 = bits == 0 ? 0 : ~UInt32(0) << (32 - bits)
            return a & mask == net
        }
    }

    static func isPublic(ipv6 b: [UInt8]) -> Bool {
        guard b.count == 16 else { return false }
        if b.allSatisfy({ $0 == 0 }) { return false }                        // ::
        if b[0..<15].allSatisfy({ $0 == 0 }) && b[15] == 1 { return false }  // ::1
        if b[0] & 0xFE == 0xFC { return false }                              // fc00::/7
        if b[0] == 0xFE && b[1] & 0xC0 == 0x80 { return false }              // fe80::/10
        if b[0..<10].allSatisfy({ $0 == 0 }) && b[10] == 0xFF && b[11] == 0xFF { // ::ffff:a.b.c.d
            let v4 = UInt32(b[12]) << 24 | UInt32(b[13]) << 16 | UInt32(b[14]) << 8 | UInt32(b[15])
            return isPublic(ipv4: v4)
        }
        return true
    }
}
