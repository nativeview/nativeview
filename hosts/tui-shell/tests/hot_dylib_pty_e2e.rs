//! Real Unix PTY end-to-end test spawning `nativeview-tui-shell --dylib <cdylib>` against a
//! freshly compiled dynamic app that emits Frame 1 `NV02` bytes and `&[]` on subsequent clean
//! frames (matching `ReactiveSurface::render_nv02_slice`), verifying that post-mount interactions
//! never fail with `Wire(Truncated)` and exit cleanly.

#![cfg(unix)]

#[path = "common/mod.rs"]
mod common;

use std::time::Duration;

use common::PtySession;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    core_realization_order, Interaction, Layout, TextContent, Visual,
};
use nativeview_test_support::loader_common::{compile_test_cdylib, TempDirGuard, SHARED_ABI_DEFS};

fn encode_pty_dylib_scene() -> Vec<u8> {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42))
            .border_width(1.0)
            .border_color(Rgba::rgb(100, 116, 139))
            .border_radius(6.0);

        let mut title = tx.spawn();
        title
            .edit::<Layout>()
            .width(Length::points(240.0))
            .height(Length::points(16.0));
        title.edit::<TextContent>().text("Hot Dylib PTY Ready");
        let title_id = title.id();

        let mut btn = tx.spawn();
        btn.edit::<Layout>()
            .width(Length::points(160.0))
            .height(Length::points(32.0));
        btn.edit::<Interaction>().focusable(true);
        btn.edit::<Visual>()
            .border_width(1.0)
            .border_color(Rgba::rgb(148, 163, 184));
        btn.edit::<TextContent>().text("Focus Target");
        let btn_id = btn.id();

        tx.set_children(NodeId::ROOT, &[title_id, btn_id]);
        tx.commit_into(&mut changes);
    }
    let mut wire = Vec::new();
    WireEncoder::default().encode(&store, &changes, &mut wire);
    wire
}

#[test]
fn real_pty_dylib_survives_clean_frames_on_input_probes_theme_and_resize() {
    let dir = TempDirGuard::new("tui-dylib-pty-e2e");
    let frame1_path = dir.path().join("frame1.nv02");
    std::fs::write(&frame1_path, encode_pty_dylib_scene()).expect("write nv02 scene");

    let src = format!(
        r#"
{SHARED_ABI_DEFS}

const FRAME1_PATH: &str = {frame1_path:?};

struct App {{
    frame1: Vec<u8>,
    rendered_first: bool,
}}

unsafe extern "C" fn create(_sid: u32) -> *mut c_void {{
    let frame1 = std::fs::read(FRAME1_PATH).unwrap_or_default();
    Box::into_raw(Box::new(App {{ frame1, rendered_first: false }})) as *mut c_void
}}

unsafe extern "C" fn destroy(h: *mut c_void) {{
    if !h.is_null() {{
        let _ = unsafe {{ Box::from_raw(h as *mut App) }};
    }}
}}

unsafe extern "C" fn render(h: *mut c_void, _frame_id: u64) -> NvBufferSlice {{
    let app = unsafe {{ &mut *(h as *mut App) }};
    if !app.rendered_first {{
        app.rendered_first = true;
        NvBufferSlice {{ ptr: app.frame1.as_ptr(), len: app.frame1.len() }}
    }} else {{
        // Clean frame contract of `ReactiveSurface::render_nv02_slice`: empty slice.
        NvBufferSlice {{ ptr: std::ptr::null(), len: 0 }}
    }}
}}

unsafe extern "C" fn dispatch_events(_h: *mut c_void, _b: NvEventBatch) -> u32 {{ 0 }}

static SURFACE_API: NvSurfaceApi = NvSurfaceApi {{
    create,
    destroy,
    render,
    dispatch_events,
    poll_work: None,
    set_wake_callback: None,
}};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {{
    if id == NV_IFACE_SURFACE {{
        &SURFACE_API as *const NvSurfaceApi as *const c_void
    }} else {{
        std::ptr::null()
    }}
}}
"#
    );
    let dylib_path = compile_test_cdylib(dir.path(), "tui_clean_frame_pty", &src);
    let dylib_str = dylib_path.to_string_lossy().into_owned();

    let mut pty = PtySession::spawn_with_args(88, 26, &["--dylib", &dylib_str]);
    pty.answer_probe(
        b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[?1u\x1b[6;16;8t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c",
    );

    let saw_initial = pty.pump_until(Duration::from_secs(5), |p, _| {
        let text = p.screen().contents();
        text.contains("Hot Dylib PTY Ready") && text.contains("Focus Target")
    });
    assert!(
        saw_initial,
        "initial dylib frame missing:\n{}",
        pty.parser.screen().contents()
    );

    // Every one of these sets `dirty = true` in the TUI loop while the dylib returns `&[]`
    // (clean frame). Previously, the very first one crashed with `Wire(Truncated)`.
    // None has to paint anything new; that the host lives and still paints shows the resize below.
    pty.write_bytes(b"\t");
    pty.write_bytes(b"\x1b[<35;10;5M");
    pty.write_bytes(b"\x1b[6;20;10t");
    pty.write_bytes(b"\x1b]11;rgb:1111/2222/3333\x1b\\");
    pty.write_bytes(b"\x1b[?997;2n");
    pty.write_bytes(b"\x1b[?997;1n");

    // Live SIGWINCH resize (`88x26` -> `104x30`) must repaint a wider border cleanly.
    pty.resize(104, 30);
    let saw_resize = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen()
            .contents()
            .lines()
            .any(|line| line.contains('╰') && line.chars().filter(|&c| c == '─').count() >= 90)
    });
    assert!(
        saw_resize,
        "expected wider border after SIGWINCH resize on --dylib host:\n{}",
        pty.parser.screen().contents()
    );
    assert!(
        !pty.raw_log.windows(15).any(|w| w == b"Wire(Truncated)"),
        "unexpected Wire(Truncated) diagnostic in PTY stream"
    );

    let teardown = pty.wait_clean_exit(b"\x1b");
    assert!(
        teardown.windows(4).any(|w| w == b"\x1b[<u"),
        "expected Kitty keyboard pop on clean exit"
    );
}
