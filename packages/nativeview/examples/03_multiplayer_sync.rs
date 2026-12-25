//! Spins up a sans-I/O multiplayer CRDT room with two connected `SyncClient`s via
//! `MemorySyncHub` and replicates an LWW register across peers with zero network setup.
//!
//! Run with:
//! ```bash
//! cargo run -p nativeview --example 03_multiplayer_sync --features sync
//! ```

use nativeview::sync::{MemorySyncHub, RoomConfig, RoomId, StateKey, SyncClient, SystemSyncRandom};

const ROOM: RoomId = RoomId::of("examples.board.1");
const TITLE: StateKey = StateKey::of("doc.title");

fn main() {
    let mut hub = MemorySyncHub::new(RoomConfig::new(ROOM));
    let client = || match SyncClient::new(ROOM, &SystemSyncRandom) {
        Ok(client) => client,
        Err(err) => {
            eprintln!("no client: {err}");
            std::process::exit(1);
        }
    };
    let alice = hub.add_client(client());
    let bob = hub.add_client(client());

    if let Err(err) = hub.pump_until_idle(1_000, 16) {
        eprintln!("handshake failed: {err:?}");
        std::process::exit(1);
    }

    if let Some(client) = hub.client_mut(alice) {
        let _ = client.set_lww(TITLE, &"Collaborative NativeView".to_owned(), 1_010);
    }
    let _ = hub.pump_until_idle(1_020, 16);

    let bob_title = hub
        .client(bob)
        .and_then(|c| c.doc().read_lww_str(TITLE))
        .unwrap_or("<missing>");
    println!("Bob received replicated title: {bob_title:?}");
}
