//! App Store & Play Store packaging hygiene checks wired into `nv build`:
//!
//! - [`permissions`]: Link-time native capability & sub-permission reachability pruning (preventing
//!   Apple `ITMS-90683` rejections and Play Store over-permission flags).
//! - [`elf_align`]: Android 16 KB ELF `PT_LOAD` and APK ZIP page alignment verification (`>= 16384`
//!   bytes, `-Wl,-z,max-page-size=16384`, `zipalign -P 16`).
//! - [`r8_rules`]: ProGuard/R8 keep-rule verification covering core JNI entrypoints and linked
//!   module hybrid callbacks.
//! - [`xcframework_abi`]: Swift XCFramework ABI stability (`BUILD_LIBRARY_FOR_DISTRIBUTION=YES`,
//!   `SKIP_INSTALL=NO`, and per-architecture public `.swiftinterface` verification).
//! - [`privacy`]: Apple `PrivacyInfo.xcprivacy` generation, exported `.ipa` validation, and
//!   release `.xcarchive` dSYM `LC_UUID` coverage verification.

pub(crate) mod elf_align;
pub(crate) mod permissions;
pub(crate) mod privacy;
pub(crate) mod r8_rules;
pub(crate) mod xcframework_abi;

#[cfg(test)]
mod policy_tests;
#[cfg(test)]
mod security_tests;
#[cfg(test)]
mod tests;
