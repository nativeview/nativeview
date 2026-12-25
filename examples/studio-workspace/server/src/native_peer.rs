//! Real Native Rust Tier-2 QUIC CRDT peer (`WireSyncTransport`) subcommand for live 3-tier E2E
//! and manual multiplayer sessions against `studio-sync-server`.

use std::io::{self, BufRead as _, Write as _};
use std::time::Duration;

use nativeview_sync::{RoomId, RoomStatus, SystemSyncRandom};
use nativeview_sync_server::{WireSyncTransport, current_epoch_ms};
use nativeview_sync_view::RoomHandle;
use nativeview_wire::{NvWireClientConfig, NvWireTransportKind, NvWireUri, ReconnectConfig};

use nativeview_studio_workspace_app::{
    DEFAULT_STUDIO_ROOM_NAME, DEFAULT_WORKSPACE_TITLE, SHARED_NOTES_KEY, SYNC_EDITS_COUNTER_KEY,
    StudioPeerMeta, WORKSPACE_TITLE_KEY, demo_login_token,
};

pub(crate) struct NativePeerArgs {
    pub host: String,
    pub quic_port: u16,
    pub cert_sha256: [u8; 32],
    pub token: String,
    pub room_name: String,
    pub peer_name: String,
}

fn format_state_line(room: &RoomHandle) -> String {
    let title = room
        .with_doc(|d| {
            d.read_lww_str(WORKSPACE_TITLE_KEY.state_key())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| DEFAULT_WORKSPACE_TITLE.to_owned());
    let notes = room.with_doc(|d| {
        d.read_rga(SHARED_NOTES_KEY.state_key())
            .map(|list| {
                list.iter_visible()
                    .filter_map(|n| match &n.value {
                        nativeview_sync::CrdtValue::Utf8(s) => Some(s.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(";;")
            })
            .unwrap_or_default()
    });
    let edits = room
        .with_doc(|d| d.read_pn_counter(SYNC_EDITS_COUNTER_KEY.state_key()))
        .unwrap_or(0);
    let online = room.online_count();
    let cursors = room
        .remote_cursors()
        .iter()
        .map(|c| {
            let person = room.person_of(c.peer_id);
            let name = person.as_ref().map_or("unknown", |p| p.name());
            format!("{name}:{:.1},{:.1}", c.x, c.y)
        })
        .collect::<Vec<_>>()
        .join(";");
    let status = match room.status() {
        RoomStatus::Connected => "connected",
        RoomStatus::Syncing => "syncing",
        RoomStatus::Connecting => "connecting",
        RoomStatus::Offline => "offline",
        RoomStatus::Refused => "refused",
    };
    format!(
        "STATE status={status} online={online} edits={edits} title={title} notes={notes} cursors={cursors}"
    )
}

pub(crate) async fn run_native_peer(args: NativePeerArgs) -> Result<(), String> {
    let room_id = if args.room_name == DEFAULT_STUDIO_ROOM_NAME {
        nativeview_studio_workspace_app::STUDIO_ROOM_ID
    } else {
        RoomId::of(&args.room_name)
    };
    let room = RoomHandle::local_client(room_id, &SystemSyncRandom);
    let room = room.map_err(|err| err.to_string())?;
    let meta = StudioPeerMeta::new("native-quic");
    let _ = room.set_local_meta(&meta);

    let token = demo_login_token(&args.token, &args.peer_name);
    let uri = NvWireUri {
        host: args.host.clone(),
        quic_port: Some(args.quic_port),
        wss_port: None,
        token: token.clone(),
        cert_sha256: Some(args.cert_sha256),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let cfg = NvWireClientConfig::new(token, format!("native:{}", args.peer_name))
        .with_cert_sha256(args.cert_sha256);

    let mut transport = WireSyncTransport::connect_sync(
        room.clone(),
        uri,
        cfg,
        ReconnectConfig::default(),
        None,
    )
    .map_err(|e| format!("native QUIC WireSyncTransport connect failed: {e}"))?;

    let connect_deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < connect_deadline {
        let _ = transport.pump(current_epoch_ms());
        if room.status() == RoomStatus::Connected {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    if room.status() != RoomStatus::Connected {
        return Err(format!(
            "native QUIC peer timed out waiting for RoomStatus::Connected (status={:?})",
            room.status()
        ));
    }
    // Advertise initial presence metadata right after joining.
    let _ = room.set_local_meta(&meta);
    let _ = transport.pump(current_epoch_ms());

    println!("PEER_READY peer_id={}", room.peer_id().0);
    let _ = io::stdout().flush();

    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::channel::<String>(32);
    std::thread::spawn(move || {
        let stdin = io::stdin();
        for line in stdin.lock().lines() {
            let Ok(text) = line else {
                break;
            };
            if cmd_tx.blocking_send(text).is_err() {
                break;
            }
        }
    });
    let mut pump_iv = tokio::time::interval(Duration::from_millis(15));
    pump_iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = pump_iv.tick() => {
                let _ = transport.pump(current_epoch_ms());
            }
            line = cmd_rx.recv() => {
                let Some(raw) = line else {
                    break;
                };
                let cmd = raw.trim();
                if cmd.is_empty() {
                    continue;
                }
                if let Some(title) = cmd.strip_prefix("SET_TITLE ") {
                    let owned = title.trim().to_owned();
                    let _ = room.set_lww(WORKSPACE_TITLE_KEY, &owned);
                    let _ = room.pn_increment(SYNC_EDITS_COUNTER_KEY.state_key(), 1);
                    let _ = transport.pump(current_epoch_ms());
                    println!("OK SET_TITLE");
                } else if let Some(note) = cmd.strip_prefix("ADD_NOTE ") {
                    let owned = note.trim().to_owned();
                    let _ = room.rga_push(SHARED_NOTES_KEY, &owned);
                    let _ = room.pn_increment(SYNC_EDITS_COUNTER_KEY.state_key(), 1);
                    let _ = transport.pump(current_epoch_ms());
                    println!("OK ADD_NOTE");
                } else if let Some(coords) = cmd.strip_prefix("SET_CURSOR ") {
                    let mut parts = coords.split_whitespace();
                    if let (Some(xs), Some(ys)) = (parts.next(), parts.next())
                        && let (Ok(x), Ok(y)) = (xs.parse::<f32>(), ys.parse::<f32>())
                    {
                        room.set_local_cursor(x, y);
                        let _ = transport.pump(current_epoch_ms());
                        println!("OK SET_CURSOR");
                    } else {
                        println!("ERR invalid SET_CURSOR args");
                    }
                } else if cmd == "STATE" {
                    let _ = transport.pump(current_epoch_ms());
                    println!("{}", format_state_line(&room));
                } else if cmd == "QUIT" {
                    println!("OK QUIT");
                    let _ = io::stdout().flush();
                    break;
                } else {
                    println!("ERR unknown command: {cmd}");
                }
                let _ = io::stdout().flush();
            }
        }
    }

    let _ = transport.disconnect_graceful(current_epoch_ms());
    Ok(())
}
