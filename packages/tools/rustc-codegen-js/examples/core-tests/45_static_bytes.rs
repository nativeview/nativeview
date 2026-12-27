//! Static resource tables and promoted byte slices must keep exact bytes and independent storage.
#![no_std]
#![no_main]

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

static PAD: [u8; 4096] = [255; 4096];
static TEXT: &[u8] =
    "One \"line\".\\\nTwo lines.\nNon-ASCII: Grüß dich 🦀. Line separators: \u{2028}\u{2029}. End."
        .as_bytes();
static BINARY: [u8; 128] = {
    let mut b = [0; 128];
    b[0] = 0xff;
    b[127] = 0x80;
    b
};

#[unsafe(no_mangle)]
pub fn rust_entry() {
    print_i32(PAD[0] as i32 + PAD[4095] as i32);
    print_usize(TEXT.len());
    print_u32(TEXT.iter().map(|b| *b as u32).sum());
    print_u32(BINARY.iter().map(|b| *b as u32).sum());
}
