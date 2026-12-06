//! Test/bench [`AssetSource`]: a named in-memory map of exact URIs to shared payloads
//! (registration replaces by name, so tests need distinct names). Loads clone one `Arc`.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use nativeview_resources::{AssetBytes, AssetError, AssetPayload, AssetSource};

/// URI → shared payload (always [`AssetBytes::Shared`], so a load clones `Arc`s only).
type Entries = RwLock<HashMap<&'static str, AssetPayload>>;

pub struct Named(pub &'static str, Entries);

impl Named {
    pub fn new(name: &'static str) -> Arc<Self> {
        Arc::new(Self(name, RwLock::default()))
    }

    pub fn insert(&self, uri: &'static str, bytes: &[u8], media_type: Option<&str>) {
        let payload = AssetPayload { bytes: AssetBytes::Shared(Arc::from(bytes)), media_type: media_type.map(Arc::from) };
        self.1.write().expect("lock").insert(uri, payload);
    }
}

impl AssetSource for Named {
    fn name(&self) -> &'static str {
        self.0
    }
    fn can_load(&self, uri: &str) -> bool {
        self.1.read().expect("lock").contains_key(uri)
    }
    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        self.1.read().expect("lock").get(uri).cloned().map(Ok)
    }
}
