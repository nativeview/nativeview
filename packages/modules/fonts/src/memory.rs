//! Deterministic headless `MemoryFonts` provider for tests and headless sessions.

use std::collections::BTreeMap;
use std::sync::Mutex;

use nativeview_abi::NvModStatus;

use crate::inspector::inspect_font;
use crate::spec::{FontCapabilities, FontsAsyncBackend, FontsBackend, RegisteredFont};

type Done<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;

struct State {
    capabilities: FontCapabilities,
    next_handle: u32,
    registered: BTreeMap<u32, RegisteredFont>,
    system_families: Vec<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            capabilities: FontCapabilities {
                register_bytes: true,
                register_file: true,
                unregister: true,
                system_families: true,
            },
            next_handle: 1,
            registered: BTreeMap::new(),
            system_families: vec!["System UI".into(), "Monospace".into()],
        }
    }
}

/// Headless font manager that validates font containers using [`inspect_font`].
#[derive(Default)]
pub struct MemoryFonts(Mutex<State>);

impl MemoryFonts {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Overrides the reported capability flags.
    pub fn set_capabilities(&self, capabilities: FontCapabilities) {
        self.state().capabilities = capabilities;
    }

    /// Sets the simulated list of OS-installed system font families.
    pub fn set_system_families(&self, families: Vec<String>) {
        self.state().system_families = families;
    }

    fn insert_validated(&self, family: &str, bytes: &[u8]) -> Result<RegisteredFont, NvModStatus> {
        let meta = inspect_font(bytes).map_err(|_| NvModStatus::Codec)?;
        let resolved_family = if !family.trim().is_empty() {
            family.trim().to_owned()
        } else if !meta.family.is_empty() {
            meta.family
        } else {
            return Err(NvModStatus::InvalidArg);
        };
        let mut s = self.state();
        let handle = s.next_handle;
        s.next_handle = s.next_handle.wrapping_add(1).max(1);
        let entry = RegisteredFont {
            handle,
            family: resolved_family,
            weight: meta.weight,
            style: meta.style,
            is_variable: meta.is_variable,
        };
        s.registered.insert(handle, entry.clone());
        Ok(entry)
    }
}

impl FontsBackend for MemoryFonts {
    fn capabilities(&self) -> Result<FontCapabilities, NvModStatus> {
        Ok(self.state().capabilities)
    }

    fn unregister(&self, handle: u32) -> Result<(), NvModStatus> {
        let mut s = self.state();
        if !s.capabilities.unregister {
            return Err(NvModStatus::Unsupported);
        }
        s.registered
            .remove(&handle)
            .map(|_| ())
            .ok_or(NvModStatus::NotFound)
    }

    fn list_registered(&self) -> Result<Vec<RegisteredFont>, NvModStatus> {
        Ok(self.state().registered.values().cloned().collect())
    }

    fn list_system_families(&self) -> Result<Vec<String>, NvModStatus> {
        let s = self.state();
        if !s.capabilities.system_families {
            return Err(NvModStatus::Unsupported);
        }
        Ok(s.system_families.clone())
    }
}

impl FontsAsyncBackend for MemoryFonts {
    fn register_bytes(
        &self,
        family: &str,
        data: &[u8],
        done: Done<RegisteredFont>,
    ) -> Option<u64> {
        if !self.state().capabilities.register_bytes {
            done(Err(NvModStatus::Unsupported));
            return None;
        }
        done(self.insert_validated(family, data));
        None
    }

    fn register_file(&self, family: &str, path: &str, done: Done<RegisteredFont>) -> Option<u64> {
        if !self.state().capabilities.register_file {
            done(Err(NvModStatus::Unsupported));
            return None;
        }
        if path.trim().is_empty() {
            done(Err(NvModStatus::InvalidArg));
            return None;
        }
        let Ok(bytes) = std::fs::read(path) else {
            done(Err(NvModStatus::NotFound));
            return None;
        };
        done(self.insert_validated(family, &bytes));
        None
    }

    fn cancel(&self, _id: u64) {}
}
