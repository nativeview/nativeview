use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;

use nativeview_example_issues_server::store::IssueStore;
use nativeview_example_issues_server::{build_issues_server_with_cors, IssuesHttpService};
use nativeview_http_hyper::serve_service_with_shutdown;
use nativeview_server::CorsPolicy;
use tokio::net::TcpListener;

#[derive(Debug, PartialEq, Eq)]
enum CliAction {
    Help,
    Run { data_file: Option<PathBuf> },
}

fn parse_cli_args<I, S>(args: I, env_data_file: Option<String>) -> Result<CliAction, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut cli_data_file: Option<PathBuf> = None;
    let mut iter = args.into_iter();
    while let Some(raw) = iter.next() {
        let arg = raw.as_ref();
        if arg == "-h" || arg == "--help" {
            return Ok(CliAction::Help);
        }
        if arg == "--data-file" {
            let next = iter
                .next()
                .ok_or_else(|| "--data-file requires a path argument".to_owned())?;
            let val = next.as_ref().trim();
            if val.is_empty() {
                return Err("--data-file path must not be empty".to_owned());
            }
            cli_data_file = Some(PathBuf::from(val));
        } else if let Some(val) = arg.strip_prefix("--data-file=") {
            let val = val.trim();
            if val.is_empty() {
                return Err("--data-file path must not be empty".to_owned());
            }
            cli_data_file = Some(PathBuf::from(val));
        } else {
            return Err(format!("unknown argument `{arg}` (try --help)"));
        }
    }

    let data_file = cli_data_file.or_else(|| {
        env_data_file
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    });
    Ok(CliAction::Run { data_file })
}

fn default_browser_origins(addr: SocketAddr) -> Vec<String> {
    let ip = match addr.ip() {
        IpAddr::V4(v4) if v4.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(v6) if v6.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        other => other,
    };
    let port = addr.port();
    let primary = match ip {
        IpAddr::V4(v4) => format!("http://{v4}:{port}"),
        IpAddr::V6(v6) => format!("http://[{v6}]:{port}"),
    };
    let mut origins = vec![primary];
    if ip.is_loopback() {
        origins.push(format!("http://localhost:{port}"));
    }
    origins
}

/// Resolves the built `hosts/web-shell/pkg/issues` bundle directory.
///
/// Respects explicit `NV_ISSUES_WASM_DIR` (empty value explicitly disables WASM for 0-JS mode).
/// When unset, auto-detects a local `hosts/web-shell/pkg/issues/manifest.json` from cwd or repo root.
fn resolve_wasm_dir() -> Option<PathBuf> {
    match std::env::var("NV_ISSUES_WASM_DIR") {
        Ok(raw) => {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
        }
        Err(_) => {
            let candidates = [
                PathBuf::from("hosts/web-shell/pkg/issues"),
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../hosts/web-shell/pkg/issues"),
            ];
            candidates
                .into_iter()
                .find(|dir| dir.join("manifest.json").is_file())
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let env_data_file = std::env::var("ISSUES_DATA_FILE")
        .ok()
        .or_else(|| std::env::var("NV_ISSUES_DATA_FILE").ok());
    let data_file = match parse_cli_args(std::env::args().skip(1), env_data_file) {
        Ok(CliAction::Help) => {
            println!(
                "Usage: nativeview-example-issues-server [--data-file <path>]\n\n\
                 Environment:\n  \
                 ISSUES_DATA_FILE      Crash-atomic binary snapshot file (overridden by --data-file)\n  \
                 NV_ISSUES_BIND        Listen address (default: 127.0.0.1:8080)\n  \
                 NV_ISSUES_ORIGIN      Allowed browser origin\n  \
                 NV_ISSUES_CORS_ORIGIN Opt-in cross-origin RPC origin\n  \
                 NV_ISSUES_WASM_DIR    Built WASM bundle directory (empty disables WASM)"
            );
            return Ok(());
        }
        Ok(CliAction::Run { data_file }) => data_file,
        Err(msg) => {
            eprintln!("error: {msg}");
            std::process::exit(2);
        }
    };

    let store = match &data_file {
        Some(path) => IssueStore::open(path)?,
        None => IssueStore::seeded(),
    };

    let bind = std::env::var("NV_ISSUES_BIND").unwrap_or_else(|_| "127.0.0.1:8080".to_owned());
    let listener = TcpListener::bind(&bind).await?;
    let local_addr = listener.local_addr()?;
    let origins = match std::env::var("NV_ISSUES_ORIGIN") {
        Ok(raw) if !raw.trim().is_empty() => vec![raw],
        _ => default_browser_origins(local_addr),
    };

    println!(
        "nativeview-example-issues-server listening on http://{local_addr} (allowed origin: {})",
        origins.join(", ")
    );
    if let Some(path) = store.path() {
        println!("  store: crash-atomic file {}", path.display());
    } else {
        println!(
            "  store: ephemeral in-memory seeded (pass --data-file <path> or ISSUES_DATA_FILE=<path> for persistence)"
        );
    }
    println!("  open http://{local_addr}/ in a browser to sign in and launch /issues");

    let cors = std::env::var("NV_ISSUES_CORS_ORIGIN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|o| CorsPolicy::allow_origins([o]));
    let server = build_issues_server_with_cors(store, origins, cors);
    let test_hooks = std::env::var("NV_ISSUES_TEST_HOOKS").is_ok_and(|v| v == "1");
    if test_hooks {
        println!("WARNING: NV_ISSUES_TEST_HOOKS=1 mounts /_test/* stream-control routes (E2E only)");
    }
    let mut svc = IssuesHttpService::new(server).with_test_hooks(test_hooks);
    if let Some(wasm_dir) = resolve_wasm_dir() {
        println!(
            "  wasm bundle: {} (streaming SSR + WASM hydration enabled)",
            wasm_dir.display()
        );
        svc = svc.with_wasm_dir(wasm_dir);
    } else {
        println!(
            "  wasm bundle: disabled (0-JS SSR mode; run ./hosts/web-shell/build.sh --dev issues to enable hydration)"
        );
    }
    serve_service_with_shutdown(listener, svc, core::future::pending::<()>()).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_data_file_overrides_env_and_validates_errors() {
        assert_eq!(
            parse_cli_args(["--data-file", "/tmp/a.nv"], Some("/tmp/b.nv".into())).unwrap(),
            CliAction::Run {
                data_file: Some(PathBuf::from("/tmp/a.nv")),
            }
        );
        assert_eq!(
            parse_cli_args(["--data-file=/tmp/c.nv"], None).unwrap(),
            CliAction::Run {
                data_file: Some(PathBuf::from("/tmp/c.nv")),
            }
        );
        assert_eq!(
            parse_cli_args::<[&str; 0], &str>([], Some(" /tmp/env.nv ".into())).unwrap(),
            CliAction::Run {
                data_file: Some(PathBuf::from("/tmp/env.nv")),
            }
        );
        assert_eq!(
            parse_cli_args::<[&str; 0], &str>([], Some("   ".into())).unwrap(),
            CliAction::Run { data_file: None }
        );
        assert_eq!(
            parse_cli_args(["--help"], None).unwrap(),
            CliAction::Help
        );
        assert!(parse_cli_args(["--data-file"], None).is_err());
        assert!(parse_cli_args(["--data-file="], None).is_err());
        assert!(parse_cli_args(["--bogus"], None).is_err());
    }
}
