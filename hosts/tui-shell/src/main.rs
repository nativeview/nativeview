//! `nativeview-tui-shell`: standalone terminal host shell for Native View Engine apps.

#![allow(dead_code)]

mod input;
mod probe;
mod tty;

fn main() {
    let _ = (
        input::VtInputDecoder::new(),
        probe::TerminalCaps::default(),
    );
}
