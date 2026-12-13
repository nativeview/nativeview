//! Android APK build, tooling discovery, Compose/View packaging, `adb`, and `apksim` launch support.

pub(crate) mod apksim;
pub(crate) mod bundle;
pub(crate) mod compose;
pub(crate) mod jdk;
pub(crate) mod run;
pub(crate) mod splash;
pub(crate) mod tools;
pub(crate) mod view;

#[cfg(test)]
mod tests;
