//! `nv debug` — live element/component inspection, hit-testing, overlay control, and ephemeral
//! style/field overrides against any host connected to a running `nv dev` daemon.

pub(crate) mod export;
mod plugin;
pub(crate) mod print_s3;
pub(crate) mod proxy;
pub(crate) mod rpc;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::time::Duration;

use clap::Subcommand;
use nativeview_engine::devtools::{
    ComponentUse, DevToolsRequest, DevToolsResponse, NodeDetailInfo, SourcePlace, TreeSnapshot,
    WarningEntry, WireValue, PSEUDO_ACTIVE, PSEUDO_DISABLED, PSEUDO_FOCUS, PSEUDO_FOCUS_VISIBLE,
    PSEUDO_HOVER,
};

use crate::dev::control::ControlRequest;
use crate::dev::session::discover_live_session;
use crate::dev::wait::{resolve_dev_client_workspace_dirs, send_control_request};
use crate::source::{print_answer, print_component_info, SourceAction};
use plugin::PluginCliAction;

#[derive(Subcommand, Debug, Clone)]
pub(crate) enum DebugAction {
    /// List live hosts currently connected to `nv dev`.
    Hosts,
    /// Dump the live element/component tree with geometry, warnings, and source locations.
    Tree {
        /// Optional subtree root `NodeId` (defaults to `NodeId::ROOT`).
        #[arg(long)]
        root: Option<u32>,
        /// Maximum traversal depth (`0` = unlimited).
        #[arg(long, default_value_t = 0)]
        depth: u16,
    },
    /// Inspect full box model, component stack, source origin, and all tables for one `NodeId`.
    Inspect {
        /// Target `NodeId`.
        node_id: u32,
        /// Include fields equal to compile-time defaults.
        #[arg(long, default_value_t = false)]
        all: bool,
    },
    /// Hit-test at logical surface coordinates `(x, y)`.
    Pick {
        /// Logical X coordinate.
        x: f32,
        /// Logical Y coordinate.
        y: f32,
        /// Also select/pin the hit node in the host's visual overlay.
        #[arg(long, default_value_t = false)]
        select: bool,
    },
    /// List all live nodes currently reporting layout warnings (`OVERFLOW_CLIP`, `ZERO_SIZE`, `OFFSCREEN`).
    Warnings,
    /// Control the host's post-scene visual overlay (`box|flash|stack|warn|pick|all|none`).
    Overlay {
        /// Overlay flags (`all`, `none`, `box|warn`, or numeric bitmask).
        #[arg(long)]
        flags: Option<String>,
        /// Select/pin a node (`<id>` or `none`).
        #[arg(long)]
        select: Option<String>,
        /// Hover a node (`<id>` or `none`).
        #[arg(long)]
        hover: Option<String>,
    },
    /// Apply an ephemeral live field override (e.g. `nv debug set 12 nv.visual.background "#ff0055"`).
    Set {
        /// Target `NodeId`.
        node_id: u32,
        /// Qualified `table.field` path (e.g. `nv.visual.background`, `nv.layout.width`, `nv.text.text`).
        target: String,
        /// New value parsed according to the field's `FieldDesc` type.
        value: String,
    },
    /// Revert ephemeral DevTools overrides for one `NodeId` or all nodes.
    Reset {
        /// Optional `NodeId` to reset (omit to reset every overridden node).
        node_id: Option<u32>,
    },
    /// Force pseudo-states on a node (`hover|focus|active|focus-visible|disabled|none`).
    Pseudo {
        /// Target `NodeId`.
        node_id: u32,
        /// Pipe-separated state names or `none`.
        states: String,
    },
    /// Inspect the live `Signal -> Memo -> Effect -> Node` causality graph and recent flushes.
    Reactivity,
    /// Run a live semantic Accessibility tree projection and WCAG audit.
    A11y,
    /// Inspect active animations, time-control state, and recomposition flush timeline.
    Timeline,
    /// Pause, resume, scale speed, or step-scrub host animation/frame playback.
    Time {
        /// Pause animation playback.
        #[arg(long, default_value_t = false)]
        pause: bool,
        /// Resume animation playback.
        #[arg(long, default_value_t = false)]
        resume: bool,
        /// Playback speed multiplier (e.g. `0.25`, `0.5`, `1.0`, `2.0`).
        #[arg(long)]
        scale: Option<f32>,
        /// Step forward by `ms` milliseconds while scrubbing.
        #[arg(long)]
        step_ms: Option<f32>,
    },
    /// List, inspect, or invoke actions on runtime-registered DevTools plugins.
    Plugin {
        #[command(subcommand)]
        action: PluginCliAction,
    },
    /// Change the source of the running app: classes, texts, and values, with undo.
    Source {
        #[command(subcommand)]
        action: SourceAction,
    },
    /// Export a unified JSON diagnostic bundle (tree, warnings, reactivity, a11y, timeline, and all plugin snapshots).
    Export {
        /// Optional output file path (writes to stdout when omitted).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Launch the detached Mode A Elements & Styles DevTools desktop window (`nv-devtools`).
    Ui {
        /// Optional direct `ws://host:port` target URL (bypasses local `nv dev` session discovery).
        #[arg(long)]
        ws: Option<String>,
        /// Initial window width in logical pixels.
        #[arg(long, default_value_t = 1120.0)]
        width: f32,
        /// Initial window height in logical pixels.
        #[arg(long, default_value_t = 740.0)]
        height: f32,
    },
    /// Internal binary stdio transport proxy used by `nv-devtools` (`[u32_le len][NV_DEVTOOLS]`).
    #[command(hide = true)]
    Proxy,
}

pub(crate) struct DebugOptions {
    pub action: DebugAction,
    pub app_path: Option<PathBuf>,
    pub package: Option<String>,
    pub host: Option<String>,
    pub timeout_ms: u64,
    pub json: bool,
}

pub(crate) fn cmd_debug(opts: DebugOptions) {
    let (repo_root, target_dir) = resolve_dev_client_workspace_dirs(opts.app_path.as_deref(), &[]);

    if let DebugAction::Ui { ref ws, width, height } = opts.action {
        if !width.is_finite() || width < 100.0 || !height.is_finite() || height < 100.0 {
            fail_cli(opts.json, "invalid --width/--height (must be finite and >= 100)", 2);
        }
        if ws.is_some() && opts.host.is_some() {
            fail_cli(opts.json, "--host cannot be combined with --ws; omit --ws to target a host via `nv dev`", 2);
        }
        if ws.is_none()
            && let Err(err) = discover_live_session(&target_dir, &repo_root, opts.package.as_deref())
        {
            fail_cli(opts.json, &err, 2);
        }
        if let Err(err) = proxy::run_debug_ui(&opts, &repo_root, &target_dir, ws.as_deref(), width, height) {
            fail_cli(opts.json, &err, 1);
        }
        return;
    }

    let session = match discover_live_session(&target_dir, &repo_root, opts.package.as_deref()) {
        Ok(s) => s,
        Err(err) => {
            if opts.json {
                println!(
                    "{}",
                    serde_json::json!({ "ok": false, "status": "no_session", "error": err })
                );
            } else {
                eprintln!("error: {err}");
            }
            std::process::exit(2);
        }
    };

    if matches!(opts.action, DebugAction::Proxy) {
        if let Err(err) = proxy::run_debug_proxy(&session, opts.host.as_deref(), opts.timeout_ms) {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
        return;
    }

    if matches!(opts.action, DebugAction::Hosts) {
        let resp = match send_control_request(
            &session,
            &ControlRequest::Status,
            Duration::from_millis(opts.timeout_ms.clamp(200, 10_000)),
        ) {
            Ok(r) => r,
            Err(err) => fail_cli(opts.json, &err, 2),
        };
        if opts.json {
            println!("{}", serde_json::to_string_pretty(&resp.hosts).unwrap_or_default());
        } else if resp.hosts.is_empty() {
            println!("No hosts connected (package={}).", session.package);
        } else {
            println!("Connected hosts (package={}):", session.package);
            for h in &resp.hosts {
                println!("  {}  kind={}  gen={}", h.id, h.kind, h.last_acked_generation);
            }
        }
        return;
    }

    if let DebugAction::Export { out } = &opts.action {
        if let Err(err) = export::run_debug_export(
            &session,
            opts.host.as_deref(),
            opts.timeout_ms,
            out.as_deref(),
            opts.json,
        ) {
            fail_cli(opts.json, &err, 1);
        }
        return;
    }

    let request = match build_request(&opts.action) {
        Ok(r) => r,
        Err(err) => fail_cli(opts.json, &err, 1),
    };

    let req_timeout_ms = crate::source::effective_request_timeout_ms(&request, opts.timeout_ms);
    let ctrl_resp = match send_control_request(
        &session,
        &ControlRequest::Debug {
            host_id: opts.host.clone(),
            request,
            timeout_ms: req_timeout_ms,
        },
        Duration::from_millis(req_timeout_ms.saturating_add(1_000)),
    ) {
        Ok(r) => r,
        Err(err) => fail_cli(opts.json, &err, 2),
    };

    let Some(debug_resp) = ctrl_resp.debug_response else {
        let msg = ctrl_resp
            .error
            .unwrap_or_else(|| format!("dev daemon returned status `{}`", ctrl_resp.status));
        fail_cli(opts.json, &msg, if ctrl_resp.status == "timeout" { 2 } else { 1 });
    };

    if opts.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&debug_resp).unwrap_or_default()
        );
        if matches!(debug_resp, DevToolsResponse::Error { .. }) {
            std::process::exit(1);
        }
        return;
    }

    match &debug_resp {
        DevToolsResponse::Tree(tree) => print_tree(tree),
        DevToolsResponse::NodeDetail(detail) => print_node_detail(detail),
        DevToolsResponse::HitTest(hit) => match hit.hit_node {
            Some(id) => {
                print!("hit #{id}");
                if let Some(r) = hit.rect {
                    print!("  rect=({:.1}, {:.1}, {:.1}x{:.1})", r.x, r.y, r.width, r.height);
                }
                if !hit.components.is_empty() {
                    print!("  components={}", component_path(&hit.components));
                }
                println!();
                if let Some(ref place) = hit.place {
                    println!("  element: {}", format_place(place));
                }
                if !hit.ancestors.is_empty() {
                    let chain: Vec<String> = hit.ancestors.iter().map(|n| format!("#{n}")).collect();
                    println!("  ancestors: {}", chain.join(" -> "));
                }
            }
            None => println!("no node hit at coordinates"),
        },
        DevToolsResponse::Warnings(list) => print_warnings(list),
        DevToolsResponse::ReactivityGraph(g) => print_s3::print_reactivity(g),
        DevToolsResponse::A11yAudit(a) => print_s3::print_a11y_audit(a),
        DevToolsResponse::Timeline(t) => print_s3::print_timeline(t),
        DevToolsResponse::PluginList(list) => print_s3::print_plugin_list(list),
        DevToolsResponse::PluginData { plugin_id, value } => {
            print_s3::print_plugin_data(plugin_id, value)
        }
        DevToolsResponse::PluginFrame(f) => println!(
            "plugin={} rev={} reset={} bytes={}",
            f.plugin_id,
            f.revision,
            f.reset,
            f.nv02_bytes.len()
        ),
        DevToolsResponse::Source(answer) => print_answer(answer),
        DevToolsResponse::Component(info) => print_component_info(info),
        DevToolsResponse::ComponentPage(status) => {
            if status.open {
                println!(
                    "component page open: {} (uses={}, repeatable={}, axes={})",
                    status.component.as_deref().unwrap_or("?"),
                    status.active_uses,
                    status.repeatable,
                    status.axes.len()
                );
            } else {
                println!("component page closed");
            }
        }
        DevToolsResponse::Ack { message, .. } => println!("{message}"),
        DevToolsResponse::Error { code, message } => {
            eprintln!("error ({code}): {message}");
            std::process::exit(1);
        }
    }
}

fn fail_cli(json: bool, msg: &str, code: i32) -> ! {
    if json {
        println!("{}", serde_json::json!({ "ok": false, "error": msg }));
    } else {
        eprintln!("error: {msg}");
    }
    std::process::exit(code);
}

fn build_request(action: &DebugAction) -> Result<DevToolsRequest, String> {
    Ok(match action {
        DebugAction::Hosts
        | DebugAction::Export { .. }
        | DebugAction::Ui { .. }
        | DebugAction::Proxy => unreachable!(),
        DebugAction::Tree { root, depth } => DevToolsRequest::GetTree {
            root: *root,
            max_depth: *depth,
        },
        DebugAction::Inspect { node_id, all } => DevToolsRequest::GetNodeDetail {
            node_id: *node_id,
            include_defaults: *all,
        },
        DebugAction::Pick { x, y, select } => DevToolsRequest::HitTest {
            x: *x,
            y: *y,
            select: *select,
        },
        DebugAction::Warnings => DevToolsRequest::GetWarnings,
        DebugAction::Overlay {
            flags,
            select,
            hover,
        } => DevToolsRequest::SetOverlay {
            flags: flags.as_deref().map(parse_overlay_flags).transpose()?,
            selected: select.as_deref().map(parse_opt_node).transpose()?,
            hovered: hover.as_deref().map(parse_opt_node).transpose()?,
        },
        DebugAction::Set {
            node_id,
            target,
            value,
        } => {
            let (table, field) = target.rsplit_once('.').ok_or_else(|| {
                format!("expected `<table.field>` (e.g. `nv.visual.background`), got `{target}`")
            })?;
            DevToolsRequest::SetFieldOverride {
                node_id: *node_id,
                table: table.to_owned(),
                field: field.to_owned(),
                value: WireValue::None,
                raw_text: Some(value.clone()),
            }
        }
        DebugAction::Reset { node_id } => DevToolsRequest::ResetOverrides { node_id: *node_id },
        DebugAction::Pseudo { node_id, states } => DevToolsRequest::SetForcedPseudo {
            node_id: *node_id,
            pseudo_mask: parse_pseudo_mask(states)?,
        },
        DebugAction::Reactivity => DevToolsRequest::GetReactivityGraph,
        DebugAction::A11y => DevToolsRequest::GetA11yAudit,
        DebugAction::Timeline => DevToolsRequest::GetTimeline,
        DebugAction::Time {
            pause,
            resume,
            scale,
            step_ms,
        } => {
            if *pause && *resume {
                return Err("cannot specify both `--pause` and `--resume`".to_owned());
            }
            let paused = if *pause {
                Some(true)
            } else if *resume {
                Some(false)
            } else {
                None
            };
            DevToolsRequest::SetTimeControl {
                paused,
                time_scale: *scale,
                step_ms: *step_ms,
            }
        }
        DebugAction::Plugin { action } => action.request()?,
        DebugAction::Source { action } => DevToolsRequest::Source(action.request()?),
    })
}

fn parse_opt_node(raw: &str) -> Result<Option<u32>, String> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("none") || s == "0" {
        return Ok(None);
    }
    let s = s.strip_prefix('#').unwrap_or(s);
    s.parse::<u32>()
        .map(Some)
        .map_err(|e| format!("invalid node id `{raw}`: {e}"))
}

fn parse_overlay_flags(raw: &str) -> Result<u8, String> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("none") || s == "0" {
        return Ok(0);
    }
    if s.eq_ignore_ascii_case("all") {
        return Ok(0x1F);
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u8::from_str_radix(hex, 16)
            .map_err(|e| format!("invalid hex overlay flags `{raw}`: {e}"));
    }
    if let Ok(n) = s.parse::<u8>() {
        return Ok(n);
    }
    let mut mask = 0u8;
    for part in s.split(['|', ',']).map(str::trim).filter(|p| !p.is_empty()) {
        const FLAGS: [(&str, u8); 10] = [
            ("box", 1 << 0),
            ("box_model", 1 << 0),
            ("flash", 1 << 1),
            ("paint_flashes", 1 << 1),
            ("stack", 1 << 2),
            ("stacking", 1 << 2),
            ("warn", 1 << 3),
            ("warnings", 1 << 3),
            ("pick", 1 << 4),
            ("picker", 1 << 4),
        ];
        mask |= nativeview_abi::lookup_ignore_ascii_case(&FLAGS, part).ok_or_else(|| {
            format!("unknown overlay flag `{part}` (expected box|flash|stack|warn|pick|all|none)")
        })?;
    }
    Ok(mask)
}

pub(crate) fn parse_pseudo_mask(raw: &str) -> Result<u8, String> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("none") || s == "0" {
        return Ok(0);
    }
    let mut mask = 0u8;
    for part in s.split(['|', ',']).map(str::trim).filter(|p| !p.is_empty()) {
        const STATES: [(&str, u8); 11] = [
            ("hover", PSEUDO_HOVER),
            (":hover", PSEUDO_HOVER),
            ("active", PSEUDO_ACTIVE),
            (":active", PSEUDO_ACTIVE),
            ("focus", PSEUDO_FOCUS),
            (":focus", PSEUDO_FOCUS),
            ("focus-visible", PSEUDO_FOCUS_VISIBLE),
            ("focus_visible", PSEUDO_FOCUS_VISIBLE),
            (":focus-visible", PSEUDO_FOCUS_VISIBLE),
            ("disabled", PSEUDO_DISABLED),
            (":disabled", PSEUDO_DISABLED),
        ];
        mask |= nativeview_abi::lookup_ignore_ascii_case(&STATES, part).ok_or_else(|| {
            format!("unknown pseudo state `{part}` (expected hover|active|focus|focus-visible|disabled|none)")
        })?;
    }
    Ok(mask)
}

pub(crate) fn format_warnings(bits: u8) -> String {
    let mut parts = Vec::new();
    if bits & (1 << 0) != 0 { parts.push("ZERO_SIZE"); }
    if bits & (1 << 1) != 0 { parts.push("OVERFLOW_CLIP"); }
    if bits & (1 << 2) != 0 { parts.push("OFFSCREEN"); }
    parts.join("|")
}

/// `src/card.rs:3:9  Node(class: "p-4")`
fn format_place(place: &SourcePlace) -> String {
    match place.code {
        Some(ref code) => format!("{place}  {code}"),
        None => place.to_string(),
    }
}

fn component_path(components: &[ComponentUse]) -> String {
    let names: Vec<&str> = components.iter().map(|c| c.name.as_str()).collect();
    names.join(" > ")
}

fn print_tree(tree: &TreeSnapshot) {
    println!(
        "Viewport {:.0}x{:.0} @{:.1}x  nodes={}  overlay=0x{:02x}",
        tree.viewport_w, tree.viewport_h, tree.scale_factor, tree.total_live_nodes, tree.overlay_flags
    );
    for n in &tree.nodes {
        let indent = "  ".repeat(usize::from(n.depth));
        print!("{indent}#{} <{}>", n.node_id.raw(), n.primary_table);
        if let Some(ref c) = n.component {
            print!(" [{c}]");
        }
        if let Some(ref tid) = n.test_id {
            print!(" test_id={tid:?}");
        }
        if let Some(ref txt) = n.text_preview {
            print!(" {txt:?}");
        }
        if let Some(r) = n.rect {
            print!(" ({:.0},{:.0} {:.0}x{:.0})", r.x, r.y, r.width, r.height);
        }
        if let Some(ref place) = n.place {
            print!(" @ {place}");
        }
        if n.warnings != 0 {
            print!(" WARN[{}]", format_warnings(n.warnings));
        }
        if n.has_overrides {
            print!(" *edited");
        }
        println!();
    }
}

fn print_node_detail(d: &NodeDetailInfo) {
    println!("Node #{} <{}> (parent=#{}, children={})", d.node_id.raw(), d.primary_table, d.parent_id.raw(), d.children.len());
    if let Some(ref place) = d.place {
        println!("  element:    {}", format_place(place));
    }
    if !d.parent_id.is_null() && d.place.is_none() && d.components.is_empty() {
        println!("  element:    not recorded (needs the `origins` feature; an app with its own `NvApp` forwards `inspect`)");
    }
    if let Some(last) = d.components.last() {
        println!("  components: {}", component_path(&d.components));
        if let Some(ref defined) = last.defined {
            println!("    defined:  {}", format_place(defined));
        }
        if let Some(ref used) = last.used {
            println!("    used:     {}", format_place(used));
        }
        for (name, place) in &last.inputs {
            println!("    {name}: {}", format_place(place));
        }
    }
    if let Some(ref tid) = d.test_id {
        println!("  test_id:    {tid}");
    }
    if let Some(r) = d.rect {
        println!("  rect:       x={:.1} y={:.1} w={:.1} h={:.1}", r.x, r.y, r.width, r.height);
    }
    if let Some(b) = d.box_edges {
        println!(
            "  box:        margin={:?} border={:?} padding={:?} content={:.1}x{:.1}",
            b.margin, b.border, b.padding, b.content_w, b.content_h
        );
    }
    if d.warnings != 0 {
        println!("  warnings:   {}", format_warnings(d.warnings));
    }
    if d.stacking_reasons != 0 || d.z_index.is_some() {
        println!("  stacking:   reasons=0x{:02x} z_index={:?}", d.stacking_reasons, d.z_index.map(|z| z.raw()));
    }
    if d.dirty_commits > 0 || d.paint_reemits > 0 || d.layout_commits > 0 {
        println!(
            "  heat:       dirty={} paint={} layout={}",
            d.dirty_commits, d.paint_reemits, d.layout_commits
        );
    }
    if d.forced_pseudo != 0 {
        println!("  pseudo:     0x{:02x}", d.forced_pseudo);
    }
    if !d.overridden_fields.is_empty() {
        let names: Vec<&str> = d.overridden_fields.iter().map(|(_, f)| f.as_str()).collect();
        println!("  overrides:  {}", names.join(", "));
    }
    for t in &d.tables {
        println!("  [{}]{}", t.name, if t.inherited { " (inherited)" } else { "" });
        if !t.events.is_empty() {
            println!("    listeners: {}", t.events.join(", "));
        }
        for f in &t.fields {
            let exp = if f.is_explicit { " (explicit)" } else { "" };
            print!("    {}: {}{}", f.name, f.value.display_compact(), exp);
            match f.places.as_slice() {
                [] => println!(),
                [place] => println!("  @ {}", format_place(place)),
                [place, others @ ..] => println!("  @ {}  (+{} more)", format_place(place), others.len()),
            }
        }
    }
}

fn print_warnings(list: &[WarningEntry]) {
    if list.is_empty() {
        println!("No layout warnings.");
        return;
    }
    for w in list {
        print!("#{} <{}> [{}]", w.node_id.raw(), w.primary_table, format_warnings(w.warnings));
        if let Some(ref c) = w.component {
            print!(" ({c})");
        }
        if let Some(ref tid) = w.test_id {
            print!(" test_id={tid:?}");
        }
        if let Some(r) = w.rect {
            print!(" ({:.0},{:.0} {:.0}x{:.0})", r.x, r.y, r.width, r.height);
        }
        if let Some(ref place) = w.place {
            print!(" @ {}", format_place(place));
        }
        println!();
    }
}
