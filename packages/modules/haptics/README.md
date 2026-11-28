# `nve-haptics`

Standalone opt-in tactile haptic feedback capability module (`packages/modules/haptics`, **Capability Module layer**) with lock-free `ServiceSlots` dispatch, wire-free Direct-First C-ABI ops, and C ABI codecs.

## Key Public API

- `NVE_MOD_HAPTICS_SERVICE_ID`, `HapticsBackend`, `MemoryHaptics`, `NativeHaptics`
- `ImpactStyle`, `NotificationHaptic`, `RecordedHaptic`
- `METHOD_IMPACT`, `METHOD_NOTIFICATION`, `METHOD_SELECTION`, `DirectHapticsClient`, `NveModHapticsHostOps`, `box_haptics_host_ops`, `box_haptics_backend_host_ops`

```rust
use nve_haptics::{HapticsBackend, ImpactStyle, MemoryHaptics};

let haptics = MemoryHaptics::new();
haptics.impact(ImpactStyle::Medium).unwrap();
assert_eq!(haptics.log().len(), 1);
```

## Dependency Invariants

- **Depends on**: `nve-abi`, `nve-host-services`.
- **Must NOT depend on**: `nve-backend-*`, `web-sys`, `skia-safe`, `dioxus*`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nve-haptics
```
