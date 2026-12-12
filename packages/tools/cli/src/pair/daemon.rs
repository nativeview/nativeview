//! Background pairing server thread spawning and foreground `nv pair` command runner.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use crossbeam_channel::{bounded, unbounded, Sender};
use nativeview_abi::SurfaceId;

use super::format::{
    format_pair_banner_with_lan, format_pair_ready_line, format_pairing_uri, format_ws_url,
    resolve_dylib_path, resolve_or_generate_token,
};
use super::lan_qr;
use super::{
    PairDaemonEvent, PairErrorLog, PairOptions, PairSession, PairedHotApp, StartedPairServer,
};

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_dylib_pair_thread(
    dylib_path: PathBuf,
    host: String,
    udp_port: u16,
    ws_port: u16,
    token: String,
    width: f32,
    height: f32,
    fps: u32,
    daemon_tx: Option<Sender<PairDaemonEvent>>,
    log_err: Option<PairErrorLog>,
) -> Result<StartedPairServer, String> {
    let (ctrl_tx, ctrl_rx) = unbounded();
    let (ready_tx, ready_rx) = bounded::<Result<StartedPairServer, String>>(1);

    let ctrl_tx_ret = ctrl_tx.clone();
    std::thread::Builder::new()
        .name("nv-cli-pair-session".into())
        .spawn(move || {
            let app = match PairedHotApp::load(&dylib_path, SurfaceId::ROOT) {
                Ok(a) => a,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let mut session = match PairSession::start_with_logger(
                app,
                &host,
                udp_port,
                ws_port,
                token.clone(),
                width,
                height,
                log_err,
            ) {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            session.set_daemon_event_tx(daemon_tx);
            let udp_addr = session.udp_addr();
            let ws_addr = session.ws_addr();
            let cert_sha256 = session.cert_sha256();
            let cert_hash_hex = session.cert_sha256_hex();
            let lan_host = lan_qr::resolve_lan_host(&host);
            let banner = format_pair_banner_with_lan(
                &dylib_path,
                &host,
                lan_host.as_deref(),
                udp_addr,
                ws_addr,
                &token,
                &cert_sha256,
                &cert_hash_hex,
                width,
                height,
            );
            let ws_url = format_ws_url(&host, ws_addr.port());
            let uri = format_pairing_uri(
                &host,
                udp_addr.port(),
                ws_addr.port(),
                &token,
                Some(&cert_sha256),
                width,
                height,
            );
            let lan_uri = lan_host.as_deref().map(|lan| {
                format_pairing_uri(
                    lan,
                    udp_addr.port(),
                    ws_addr.port(),
                    &token,
                    Some(&cert_sha256),
                    width,
                    height,
                )
            });
            let _ = ready_tx.send(Ok(StartedPairServer {
                control_tx: ctrl_tx_ret,
                banner,
                udp_addr,
                ws_addr,
                ws_url,
                uri,
                lan_host,
                lan_uri,
                cert_hash_hex,
                token,
            }));
            session.run_until(fps, &AtomicBool::new(false), Some(&ctrl_rx));
        })
        .map_err(|e| format!("spawn pairing thread: {e}"))?;

    ready_rx
        .recv()
        .map_err(|_| "pairing thread exited before startup".to_owned())?
}

pub(crate) fn cmd_pair(opts: PairOptions) {
    let dylib_path = resolve_dylib_path(opts.dylib, opts.package.as_deref()).unwrap_or_else(|e| {
        eprintln!("pair failed: {e}");
        std::process::exit(1);
    });
    let token = resolve_or_generate_token(opts.token);
    let app = PairedHotApp::load(&dylib_path, SurfaceId::ROOT).unwrap_or_else(|e| {
        eprintln!("failed to load {}: {e}", dylib_path.display());
        std::process::exit(1);
    });
    let mut session = PairSession::start(
        app,
        &opts.host,
        opts.udp_port,
        opts.ws_port,
        token.clone(),
        opts.width,
        opts.height,
    )
    .unwrap_or_else(|e| {
        eprintln!("failed to start pairing server: {e}");
        std::process::exit(1);
    });

    let cert_hash = session.cert_sha256();
    let cert_hash_hex = session.cert_sha256_hex();
    let lan_host = lan_qr::resolve_lan_host(&opts.host);
    print!(
        "{}",
        format_pair_banner_with_lan(
            &dylib_path,
            &opts.host,
            lan_host.as_deref(),
            session.udp_addr(),
            session.ws_addr(),
            &token,
            &cert_hash,
            &cert_hash_hex,
            opts.width,
            opts.height,
        )
    );
    println!(
        "{}",
        format_pair_ready_line(
            &opts.host,
            session.udp_addr(),
            session.ws_addr(),
            &token,
            &cert_hash_hex
        )
    );
    println!("Streaming live NvWireFrame v2 frames & listening for remote EventBatch (Ctrl-C to stop)...");
    let _ = std::io::stdout().flush();
    session.run_until(opts.fps, &AtomicBool::new(false), None);
}
