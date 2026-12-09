# `nativeview-vault`

Cross-platform authenticated encryption, OS keychain master-key storage (via `nativeview-secure-store`), passphrase-wrapped portable transfer bundles, and checksummed recovery keys for NativeView applications.

## Capabilities

- **Keychain-backed master key (`KeychainVault<S>`)**: generates a 256-bit `MasterKey` via `getrandom` on first launch and persists it through any `SecureStoreBackend` (`NativeSecureStore` on macOS/iOS/Windows/Linux/Android, `MemorySecureStore` in tests).
- **Domain-separated AEAD envelopes (`seal` / `open`)**: derives per-domain subkeys with HKDF-SHA256 and encrypts payloads with XChaCha20-Poly1305 (24-byte random nonce, authenticated versioned header + caller AAD).
- **Portable device-to-device transfer (`seal_portable` / `open_portable`, `export_key_bundle` / `import_key_bundle`)**: derives an Argon2id wrapping key from a user passphrase with random 16-byte salt and bounds-checked header parameters so encrypted vault files can move safely across operating systems.
- **Recovery key backup (`MasterKey::to_recovery_key` / `MasterKey::from_recovery_key`)**: Crockford Base32 encoding of the 256-bit master key with a 16-bit SHA-256 checksum for paper/password-manager backup and zero-knowledge file sync across devices.

## Verification

```sh
cargo test -p nativeview-vault
```
