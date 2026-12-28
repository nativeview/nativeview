//! Unit tests for declarative [`TerminalChrome`] (`OSC 0`, `OSC 9;4`, `OSC 7501`, `OSC 7577`)
//! verifying exact upstream `charmbracelet/x/ansi` & Rex wire vectors, sanitization, dirty-mask
//! semantics, exit preservation rules, and [`TuiBackend`] chrome wiring.

use base64::engine::general_purpose::STANDARD as BASE64_STD;
use base64::Engine as _;

use super::chrome::{
    write_osc0_title, write_osc7501_status, write_osc7577_clear, write_osc7577_resume,
    write_osc94_indicator, Osc94Indicator, ProgramResume, ProgramStatus, ProgramStatusKind,
    TerminalChrome, OSC7577_TOKEN_ENV,
};
use super::AnsiFlusher;
use crate::cell::CellBuffer;
use crate::color::ColorDepth;
use crate::terminal::tty::{LEAVE_TUI_MODES, LEAVE_TUI_MODES_NO_ALT};
use crate::TuiBackend;

const RESUME_TEST_TOKEN: &str = "dummy-token-replace-me";
const RESUME_TEST_TIME: u64 = 1_795_543_200;

#[test]
fn osc0_title_sanitizes_control_chars_and_caps_utf8_at_256_bytes() {
    let mut out = Vec::new();
    write_osc0_title(&mut out, Some("Hello\x00\x07\x1b]2;evil\x7f\u{009c} World\n\t!"));
    assert_eq!(out, b"\x1b]0;Hello]2;evil World!\x1b\\");

    // Empty / None clears title cleanly.
    out.clear();
    write_osc0_title(&mut out, None);
    assert_eq!(out, b"\x1b]0;\x1b\\");

    // 256-byte cap never splits a 2-byte UTF-8 character (`é` = 2 bytes).
    let long_utf8 = format!("x{}", "é".repeat(200));
    out.clear();
    write_osc0_title(&mut out, Some(&long_utf8));
    let s = std::str::from_utf8(&out).expect("must remain valid UTF-8");
    let body = s
        .strip_prefix("\x1b]0;")
        .and_then(|rest| rest.strip_suffix("\x1b\\"))
        .expect("OSC 0 framing");
    assert_eq!(body.len(), 255, "1 + 127*2 = 255 bytes without splitting UTF-8");
    assert!(body.starts_with('x'));
}

#[test]
fn osc94_indicator_variants_clamping_and_teardown() {
    let cases = [
        (None, "\x1b]9;4;0\x1b\\"),
        (Some(Osc94Indicator::Normal(0)), "\x1b]9;4;1;0\x1b\\"),
        (Some(Osc94Indicator::Normal(50)), "\x1b]9;4;1;50\x1b\\"),
        (Some(Osc94Indicator::Normal(200)), "\x1b]9;4;1;100\x1b\\"),
        (Some(Osc94Indicator::Error(42)), "\x1b]9;4;2;42\x1b\\"),
        (Some(Osc94Indicator::Error(255)), "\x1b]9;4;2;100\x1b\\"),
        (Some(Osc94Indicator::Indeterminate), "\x1b]9;4;3\x1b\\"),
        (Some(Osc94Indicator::Warning(75)), "\x1b]9;4;4;75\x1b\\"),
        (Some(Osc94Indicator::Warning(150)), "\x1b]9;4;4;100\x1b\\"),
    ];
    for (ind, want) in cases {
        let mut out = Vec::new();
        write_osc94_indicator(&mut out, ind);
        assert_eq!(std::str::from_utf8(&out).unwrap(), want, "case {ind:?}");
    }

    // Setting Normal(150) then Normal(100) must not re-dirty because both clamp to 100.
    let mut chrome = TerminalChrome::new();
    assert!(chrome.set_indicator(Some(Osc94Indicator::Normal(150))));
    assert_eq!(chrome.indicator(), Some(Osc94Indicator::Normal(100)));
    let mut out = Vec::new();
    assert!(chrome.flush_dirty(&mut out));
    assert_eq!(out, b"\x1b]9;4;1;100\x1b\\");
    assert!(!chrome.set_indicator(Some(Osc94Indicator::Normal(100))));
    assert!(!chrome.is_dirty());

    // TtyDriver::park uses these two exit sequences before SIGTSTP.
    for seq in [LEAVE_TUI_MODES, LEAVE_TUI_MODES_NO_ALT] {
        assert_eq!(seq.windows(9).filter(|w| *w == b"\x1b]9;4;0\x1b\\").count(), 1);
    }
    chrome.mark_all_active_dirty();
    out.clear();
    assert!(chrome.flush_dirty(&mut out));
    assert_eq!(out, b"\x1b]9;4;1;100\x1b\\");
}

#[test]
fn osc7501_matches_charmbracelet_x_ansi_vectors() {
    let cases: &[(&str, Option<ProgramStatus>, &str)] = &[
        ("none clears all", None, "\x1b]7501;state=clear\x07"),
        (
            "minimal working",
            Some(ProgramStatus::working()),
            "\x1b]7501;state=working\x07",
        ),
        (
            "spec example terraform",
            Some(
                ProgramStatus::blocked(Some(ProgramStatusKind::Permission))
                    .with_app("terraform")
                    .with_message("Apply 3 to add, 1 to change, 0 to destroy?"),
            ),
            "\x1b]7501;state=blocked:kind=permission:app=terraform:msg=QXBwbHkgMyB0byBhZGQsIDEgdG8gY2hhbmdlLCAwIHRvIGRlc3Ryb3k/\x07",
        ),
        (
            "all keys",
            Some(
                ProgramStatus::working()
                    .with_id("us-east")
                    .with_title("US East")
                    .with_percent(40)
                    .with_message("Pushing image"),
            ),
            "\x1b]7501;state=working:id=us-east:progress=40:title=VVMgRWFzdA==:msg=UHVzaGluZyBpbWFnZQ==\x07",
        ),
        (
            "percent clamped",
            Some(ProgramStatus::blocked(None).with_percent(250)),
            "\x1b]7501;state=blocked:progress=100\x07",
        ),
        (
            "zero percent",
            Some(ProgramStatus::working().with_percent(0)),
            "\x1b]7501;state=working:progress=0\x07",
        ),
        (
            "percent ignored for done",
            Some(ProgramStatus::done().with_percent(50)),
            "\x1b]7501;state=done\x07",
        ),
        (
            "blocked question and auth kinds",
            Some(ProgramStatus::blocked(Some(ProgramStatusKind::Auth))),
            "\x1b]7501;state=blocked:kind=auth\x07",
        ),
        (
            "blocked question kind",
            Some(ProgramStatus::blocked(Some(ProgramStatusKind::Question))),
            "\x1b]7501;state=blocked:kind=question\x07",
        ),
        (
            "invalid app omitted",
            Some(ProgramStatus::idle().with_app("my app")),
            "\x1b]7501;state=idle\x07",
        ),
        (
            "control chars collapsed",
            Some(ProgramStatus::error().with_message("  a\n\tb\x1b]2;x\x07 \u{009b}c  ")),
            "\x1b]7501;state=error:msg=YSBiIF0yO3ggICBj\x07",
        ),
        (
            "only control chars omitted",
            Some(ProgramStatus::error().with_message("\n\n")),
            "\x1b]7501;state=error\x07",
        ),
        (
            "clear ignores extra fields",
            Some(ProgramStatus::clear().with_app("x").with_message("y")),
            "\x1b]7501;state=clear\x07",
        ),
        (
            "clear with id",
            Some(ProgramStatus::clear().with_id("eu-west")),
            "\x1b]7501;state=clear:id=eu-west\x07",
        ),
        (
            "nested id",
            Some(ProgramStatus::idle().with_id("build/test")),
            "\x1b]7501;state=idle:id=build/test\x07",
        ),
        (
            "invalid id char emits nothing",
            Some(ProgramStatus::idle().with_id("a b")),
            "",
        ),
        (
            "invalid id empty segment emits nothing",
            Some(ProgramStatus::idle().with_id("a//b")),
            "",
        ),
        (
            "invalid id depth emits nothing",
            Some(ProgramStatus::idle().with_id("a/b/c/d/e/f/g/h/i")),
            "",
        ),
        (
            "invalid id segment length emits nothing",
            Some(ProgramStatus::idle().with_id("a".repeat(33))),
            "",
        ),
    ];

    for (name, status, want) in cases {
        let mut out = Vec::new();
        write_osc7501_status(&mut out, status.as_ref());
        assert_eq!(std::str::from_utf8(&out).unwrap(), *want, "case {name}");
    }

    // UTF-8 safe 2048-byte message truncation (matching charmbracelet/x TestProgramStatusTruncation).
    let long_msg = format!("x{}", "é".repeat(1100));
    let status = ProgramStatus::done().with_message(long_msg);
    let mut out = Vec::new();
    write_osc7501_status(&mut out, Some(&status));
    let seq = std::str::from_utf8(&out).unwrap();
    let enc = seq
        .strip_prefix("\x1b]7501;state=done:msg=")
        .and_then(|s| s.strip_suffix('\x07'))
        .expect("OSC 7501 msg prefix/suffix");
    let dec = BASE64_STD.decode(enc).expect("valid base64");
    assert_eq!(dec.len(), 2047);
    assert!(seq.len() <= 4096);
}

#[test]
fn osc7577_matches_charmbracelet_x_ansi_vectors_and_limits() {
    // Official spec & charmbracelet/x/ansi/programresume_test.go vectors.
    let home_prefix = ["/", "home", "/user"].concat();
    let vim_session = format!("{home_prefix}/.local/state/nvim/sessions/8f2c1d.vim");
    let project_dir = format!("{home_prefix}/src/project");
    let cases = [
        (
            "neovim",
            74_877u32,
            ProgramResume::new(["nvim", "-S", vim_session.as_str()]),
            "\x1b]7577;pid=74877:time=1795543200:argv=bnZpbQ==,LVM=,L2hvbWUvdXNlci8ubG9jYWwvc3RhdGUvbnZpbS9zZXNzaW9ucy84ZjJjMWQudmlt:mac=9dbb99bfb856749a87563839d7ce9062818d78cf25909db93f309e0cd3b1909b\x07",
        ),
        (
            "lazygit with dir",
            74_877u32,
            ProgramResume::new(["lazygit"]).with_dir(project_dir),
            "\x1b]7577;pid=74877:time=1795543200:argv=bGF6eWdpdA==:cwd=L2hvbWUvdXNlci9zcmMvcHJvamVjdA==:mac=35cb909805c380336efd3689a125acc774a9dec8422a1d21492ebec06ca758e1\x07",
        ),
        (
            "wrapper",
            90_412u32,
            ProgramResume::new(["resume-wrap", "ssh", "devbox"]),
            "\x1b]7577;pid=90412:time=1795543200:argv=cmVzdW1lLXdyYXA=,c3No,ZGV2Ym94:mac=e76149d0ba54a83570ffab0583867dacdfa23928ba9d18604f0badea88b62b65\x07",
        ),
    ];
    for (name, pid, resume, want) in cases {
        let mut out = Vec::new();
        assert!(write_osc7577_resume(&mut out, RESUME_TEST_TOKEN, pid, RESUME_TEST_TIME, &resume));
        assert_eq!(std::str::from_utf8(&out).unwrap(), want, "case {name}");
    }

    // ClearProgramResume vector.
    let mut clear_out = Vec::new();
    assert!(write_osc7577_clear(&mut clear_out, RESUME_TEST_TOKEN, 74_877, RESUME_TEST_TIME));
    assert_eq!(
        std::str::from_utf8(&clear_out).unwrap(),
        "\x1b]7577;pid=74877:time=1795543200:clear=1:mac=c30603369f98fef581a4098be889175b0c74f0641e49f8b25f4326cb38f97c93\x07"
    );

    // Special args (empty argument, absolute program, shell metachars stay literal).
    for (args, expected_part) in [
        (vec!["a", ""], ":argv=YQ==,:mac="),
        (vec!["/usr/bin/vim"], ":argv=L3Vzci9iaW4vdmlt:mac="),
        (vec!["sh", "$(reboot); a"], ":argv=c2g=,JChyZWJvb3QpOyBh:mac="),
    ] {
        let mut out = Vec::new();
        assert!(write_osc7577_resume(
            &mut out,
            RESUME_TEST_TOKEN,
            1,
            RESUME_TEST_TIME,
            &ProgramResume::new(args),
        ));
        let s = std::str::from_utf8(&out).unwrap();
        assert!(s.contains(expected_part), "got {s:?}, want {expected_part:?}");
    }

    // Invalid inputs emit nothing.
    let invalid_cases = [
        ProgramResume { args: vec![], dir: Some("/".into()) },
        ProgramResume::new([""]),
        ProgramResume::new(["./run.sh"]),
        ProgramResume::new(["bin/app"]),
        ProgramResume::new(["-sh"]),
        ProgramResume::new(["nvim"]).with_dir("project"),
        ProgramResume::new(["nvim", "a\nb"]),
        ProgramResume::new(["nvim", "a\u{0085}b"]),
        ProgramResume::new(["nvim"]).with_dir("/a\x7f"),
    ];
    for bad in invalid_cases {
        let mut out = Vec::new();
        assert!(!write_osc7577_resume(&mut out, RESUME_TEST_TOKEN, 1, RESUME_TEST_TIME, &bad));
        assert!(out.is_empty());
    }
    let valid = ProgramResume::new(["nvim"]);
    let mut out = Vec::new();
    assert!(!write_osc7577_resume(&mut out, "", 1, RESUME_TEST_TIME, &valid));
    assert!(!write_osc7577_resume(&mut out, RESUME_TEST_TOKEN, 0, RESUME_TEST_TIME, &valid));
    assert!(!write_osc7577_resume(&mut out, RESUME_TEST_TOKEN, 1, 0, &valid));
    assert!(!write_osc7577_clear(&mut out, "", 1, RESUME_TEST_TIME));
    assert!(out.is_empty());

    // Over-limits (> 64 args or > 2048 bytes) prepend signed clear=1.
    let mut clear_pid1 = Vec::new();
    write_osc7577_clear(&mut clear_pid1, RESUME_TEST_TOKEN, 1, RESUME_TEST_TIME);
    let clear_str = std::str::from_utf8(&clear_pid1).unwrap();

    let mut within_64 = vec!["nvim".to_string()];
    within_64.extend(std::iter::repeat_n(String::new(), 63));
    let mut out = Vec::new();
    write_osc7577_resume(&mut out, RESUME_TEST_TOKEN, 1, RESUME_TEST_TIME, &ProgramResume { args: within_64, dir: None });
    assert!(!std::str::from_utf8(&out).unwrap().starts_with(clear_str));

    let mut over_64 = vec!["nvim".to_string()];
    over_64.extend(std::iter::repeat_n(String::new(), 64));
    out.clear();
    write_osc7577_resume(&mut out, RESUME_TEST_TOKEN, 1, RESUME_TEST_TIME, &ProgramResume { args: over_64, dir: None });
    let s = std::str::from_utf8(&out).unwrap();
    let rest = s.strip_prefix(clear_str).expect("65 args must prepend clear");
    assert!(rest.starts_with("\x1b]7577;pid=1:time=1795543200:argv=bnZpbQ==,"));

    out.clear();
    write_osc7577_resume(
        &mut out,
        RESUME_TEST_TOKEN,
        1,
        RESUME_TEST_TIME,
        &ProgramResume::new(["nvim".to_string(), "a".repeat(2048)]),
    );
    let s = std::str::from_utf8(&out).unwrap();
    let rest = s.strip_prefix(clear_str).expect("> 2048 bytes must prepend clear");
    assert!(rest.starts_with("\x1b]7577;pid=1:time=1795543200:argv=bnZpbQ==,"));
}

#[test]
fn dirty_mask_resume_clear_and_mark_all_active_dirty() {
    let mut chrome = TerminalChrome::new();
    let mut out = Vec::new();

    // No-op when unset and unchanged.
    assert!(!chrome.is_dirty());
    assert!(!chrome.set_title(None));
    assert!(!chrome.set_resume(None));
    assert!(!chrome.flush_dirty_with_resume_env(&mut out, Some(RESUME_TEST_TOKEN), 74_877, RESUME_TEST_TIME));
    assert!(out.is_empty());

    // Setting resume with unset token is a no-op (writes nothing).
    assert!(chrome.set_resume(Some(ProgramResume::new(["lazygit"]))));
    assert!(!chrome.flush_dirty_with_resume_env(&mut out, None, 74_877, RESUME_TEST_TIME));
    assert!(out.is_empty());

    // Setting same resume does not re-dirty; mark_all_active_dirty marks only active fields.
    assert!(!chrome.set_resume(Some(ProgramResume::new(["lazygit"]))));
    assert!(chrome.set_title(Some("Demo".into())));
    assert!(chrome.flush_dirty_with_resume_env(&mut out, Some(RESUME_TEST_TOKEN), 74_877, RESUME_TEST_TIME));
    assert_eq!(std::str::from_utf8(&out).unwrap(), "\x1b]0;Demo\x1b\\");

    // Re-dirty active fields (title + resume, NOT unset indicator/status).
    chrome.mark_all_active_dirty();
    out.clear();
    assert!(chrome.flush_dirty_with_resume_env(&mut out, Some(RESUME_TEST_TOKEN), 74_877, RESUME_TEST_TIME));
    let s = std::str::from_utf8(&out).unwrap();
    assert!(s.contains("\x1b]0;Demo\x1b\\"), "{s:?}");
    assert!(s.contains("\x1b]7577;pid=74877:time=1795543200:argv=bGF6eWdpdA==:mac="), "{s:?}");
    assert!(!s.contains("9;4;"), "unset indicator must not emit on mark_all_active_dirty: {s:?}");
    assert!(!s.contains("7501;"), "unset status must not emit on mark_all_active_dirty: {s:?}");

    // Transitioning resume Some -> None emits signed clear=1.
    assert!(chrome.set_resume(None));
    out.clear();
    assert!(chrome.flush_dirty_with_resume_env(&mut out, Some(RESUME_TEST_TOKEN), 74_877, RESUME_TEST_TIME));
    assert_eq!(
        std::str::from_utf8(&out).unwrap(),
        "\x1b]7577;pid=74877:time=1795543200:clear=1:mac=c30603369f98fef581a4098be889175b0c74f0641e49f8b25f4326cb38f97c93\x07"
    );
}

#[test]
fn exit_chrome_preserves_done_error_and_resume_while_clearing_transient_state() {
    let mut out = Vec::new();

    // 1. Working / Blocked / Idle -> cleared on exit; title + indicator cleared; resume preserved.
    for transient in [
        ProgramStatus::working().with_message("Building"),
        ProgramStatus::blocked(Some(ProgramStatusKind::Permission)),
        ProgramStatus::idle(),
    ] {
        let mut chrome = TerminalChrome::new();
        chrome.set_title(Some("NV".into()));
        chrome.set_indicator(Some(Osc94Indicator::Normal(55)));
        chrome.set_status(Some(transient));
        chrome.set_resume(Some(ProgramResume::new(["nv-app"])));
        out.clear();
        chrome.flush_dirty_with_resume_env(&mut out, Some(RESUME_TEST_TOKEN), 74_877, RESUME_TEST_TIME);

        out.clear();
        chrome.flush_exit_with_resume_env(&mut out, Some(RESUME_TEST_TOKEN), 74_877, RESUME_TEST_TIME);
        let s = std::str::from_utf8(&out).unwrap();
        assert!(s.contains("\x1b]0;\x1b\\"), "title cleared: {s:?}");
        assert!(s.contains("\x1b]9;4;0\x1b\\"), "indicator cleared: {s:?}");
        assert!(s.contains("\x1b]7501;state=clear\x07"), "transient status cleared: {s:?}");
        assert!(!s.contains("7577"), "active resume preserved on exit: {s:?}");
    }

    // 2. Done and Error (already flushed) -> preserved on exit (no state=clear).
    for persistent in [ProgramStatus::done().with_message("OK"), ProgramStatus::error()] {
        let mut chrome = TerminalChrome::new();
        chrome.set_status(Some(persistent));
        out.clear();
        chrome.flush_dirty(&mut out);

        out.clear();
        chrome.flush_exit(&mut out);
        assert!(out.is_empty(), "flushed Done/Error must be preserved with no exit clear");
    }

    // 3. Unflushed Done set right before exit -> emitted on exit so notification survives.
    let mut chrome = TerminalChrome::new();
    chrome.set_status(Some(ProgramStatus::done().with_message("Shipped")));
    out.clear();
    chrome.flush_exit(&mut out);
    assert_eq!(
        std::str::from_utf8(&out).unwrap(),
        "\x1b]7501;state=done:msg=U2hpcHBlZA==\x07"
    );

    // 4. Unflushed Some -> None resume clear right before exit -> emits signed clear=1.
    let mut chrome = TerminalChrome::new();
    chrome.set_resume(Some(ProgramResume::new(["nv-app"])));
    chrome.flush_dirty_with_resume_env(&mut out, Some(RESUME_TEST_TOKEN), 74_877, RESUME_TEST_TIME);
    chrome.set_resume(None);
    out.clear();
    chrome.flush_exit_with_resume_env(&mut out, Some(RESUME_TEST_TOKEN), 74_877, RESUME_TEST_TIME);
    assert!(std::str::from_utf8(&out).unwrap().contains(":clear=1:mac="));
}

#[test]
fn ansi_flusher_and_tui_backend_wire_declarative_chrome() {
    let mut buf = CellBuffer::new(10, 2);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();

    // Initial empty frame commits clean baseline.
    flusher.flush(&buf, None, &mut out);
    buf.commit_present();

    // Idle frame with no chrome changes emits 0 bytes.
    out.clear();
    flusher.flush(&buf, None, &mut out);
    assert!(out.is_empty());

    // Mutate title + indicator on flusher -> next flush emits them inside sync output framing.
    assert!(flusher.chrome_mut().set_title(Some("Workbench".into())));
    assert!(flusher.chrome_mut().set_indicator(Some(Osc94Indicator::Indeterminate)));
    assert!(flusher.has_pending_chrome());
    out.clear();
    assert_eq!(flusher.flush(&buf, None, &mut out), 0);
    let s = std::str::from_utf8(&out).unwrap();
    assert!(s.starts_with("\x1b[?2026h") && s.ends_with("\x1b[?2026l"), "{s:?}");
    assert!(s.contains("\x1b]0;Workbench\x1b\\"), "{s:?}");
    assert!(s.contains("\x1b]9;4;3\x1b\\"), "{s:?}");
    assert!(!flusher.has_pending_chrome());

    // Subsequent unchanged flush emits 0 bytes.
    out.clear();
    flusher.flush(&buf, None, &mut out);
    assert!(out.is_empty());

    // TuiBackend API delegates cleanly and flushes pending chrome without repainting cells.
    let mut backend = TuiBackend::new(12, 4);
    assert!(!backend.has_pending_chrome());
    assert!(backend.set_window_title(Some("NV Shell".into())));
    assert!(backend.set_indicator(Some(Osc94Indicator::Warning(80))));
    assert!(backend.set_program_status(Some(ProgramStatus::working())));
    assert!(backend.has_pending_chrome());
    assert_eq!(backend.chrome().title(), Some("NV Shell"));

    out.clear();
    assert!(backend.flush_pending_chrome(&mut out));
    let s = std::str::from_utf8(&out).unwrap();
    assert!(s.contains("\x1b]0;NV Shell\x1b\\"), "{s:?}");
    assert!(s.contains("\x1b]9;4;4;80\x1b\\"), "{s:?}");
    assert!(s.contains("\x1b]7501;state=working\x07"), "{s:?}");
    assert!(!backend.has_pending_chrome());

    out.clear();
    backend.flush_exit_chrome(&mut out);
    let exit_s = std::str::from_utf8(&out).unwrap();
    assert!(exit_s.contains("\x1b]0;\x1b\\"), "{exit_s:?}");
    assert!(exit_s.contains("\x1b]9;4;0\x1b\\"), "{exit_s:?}");
    assert!(exit_s.contains("\x1b]7501;state=clear\x07"), "{exit_s:?}");
}

#[test]
fn exit_chrome_flushes_unflushed_title_and_indicator_clears() {
    let mut out = Vec::new();

    // Never-set chrome emits nothing on exit.
    let mut clean = TerminalChrome::new();
    clean.flush_exit(&mut out);
    assert!(out.is_empty());

    // set_title(Some("App")) -> flush -> set_title(None) -> flush_exit must still emit OSC 0 clear.
    let mut chrome = TerminalChrome::new();
    assert!(chrome.set_title(Some("App".into())));
    assert!(chrome.flush_dirty(&mut out));
    assert_eq!(out, b"\x1b]0;App\x1b\\");
    assert!(chrome.set_title(None));
    out.clear();
    chrome.flush_exit(&mut out);
    assert_eq!(out, b"\x1b]0;\x1b\\");

    // set_indicator(Some(...)) -> flush -> set_indicator(None) -> flush_exit must still emit OSC 9;4;0.
    let mut chrome = TerminalChrome::new();
    assert!(chrome.set_indicator(Some(Osc94Indicator::Normal(50))));
    out.clear();
    assert!(chrome.flush_dirty(&mut out));
    assert_eq!(out, b"\x1b]9;4;1;50\x1b\\");
    assert!(chrome.set_indicator(None));
    out.clear();
    chrome.flush_exit(&mut out);
    assert_eq!(out, b"\x1b]9;4;0\x1b\\");
}

#[test]
fn flush_skips_empty_sync_output_when_dirty_chrome_emits_no_bytes() {
    let mut buf = CellBuffer::new(10, 2);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();

    // Commit clean baseline so no cell/cursor diffs are pending.
    flusher.flush(&buf, None, &mut out);
    buf.commit_present();

    // When only DIRTY_RESUME is set and OSC7577_TOKEN is unset, flush must emit 0 bytes (no empty
    // `\x1b[?2026h\x1b[?2026l` wrapper).
    if std::env::var_os(OSC7577_TOKEN_ENV).is_none() {
        assert!(flusher.chrome_mut().set_resume(Some(ProgramResume::new(["nv-app"]))));
        assert!(flusher.has_pending_chrome());
        out.clear();
        assert_eq!(flusher.flush(&buf, None, &mut out), 0);
        assert!(out.is_empty(), "expected 0 bytes, got {:?}", String::from_utf8_lossy(&out));
        assert!(!flusher.has_pending_chrome());
    }

    // Even if OSC7577_TOKEN were set in the test env, an invalid resume emits 0 body bytes and
    // must truncate back to `frame_start` without clobbering prior contents of `out`.
    assert!(flusher.chrome_mut().set_resume(Some(ProgramResume::new([""]))));
    assert!(flusher.has_pending_chrome());
    out.clear();
    out.extend_from_slice(b"keep");
    assert_eq!(flusher.flush(&buf, None, &mut out), 0);
    assert_eq!(out, b"keep");
    assert!(!flusher.has_pending_chrome());
}
