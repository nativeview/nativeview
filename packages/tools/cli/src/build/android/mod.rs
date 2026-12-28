//! Android APK build, tooling discovery, Compose/View packaging, `adb`, and `apksim` launch support.

pub(crate) mod apksim;
pub(crate) mod bundle;
pub(crate) mod compose;
pub(crate) mod jdk;
pub(crate) mod multi_abi;
pub(crate) mod resources;
pub(crate) mod run;
pub(crate) mod tools;
pub(crate) mod view;

#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod tests;
