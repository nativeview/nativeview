/// Encoding of the `NV_EVENT_WINDOW_HOST_ENVIRONMENT` push every host sends on `NV_SERVICE_WINDOW`:
/// which toolkit it renders with (`NV_HOST_TOOLKIT_*`) and which node tables it realizes. Controls
/// with an OS-native leaf choose it only when the host declares that leaf's table; the runtime
/// replays the latest report to every app it attaches, so hosts send it after registering their
/// components and again whenever the set changes (Swift twin of `nv/host/host_environment.hpp`).
public enum NvHostEnvironment {
    /// Little-endian payload for `toolkit` and `tableKeys`: the `u32` toolkit, the `u32` key count,
    /// then each `u64` key (keys past `NV_HOST_ENVIRONMENT_MAX_TABLES` are dropped).
    public static func encode(toolkit: UInt32, tableKeys: [Key64]) -> [UInt8] {
        let count = min(tableKeys.count, Int(nvHostEnvironmentMaxTables))
        var writer = WireWriter(capacity: Int(nvHostEnvironmentHeaderBytes) + count * 8)
        writer.putU32(toolkit)
        writer.putU32(UInt32(count))
        for key in tableKeys.prefix(count) { writer.putU64(key.value) }
        return writer.bytes
    }
}
