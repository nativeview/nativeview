use std::sync::Mutex;

use hybrid_bench::{BenchPod, BenchRustHybrid};
use nativeview_abi::NvModStatus;

nativeview_abi::export_wasm_direct_alloc!();

static STR_OUT: Mutex<String> = Mutex::new(String::new());
static BYTES_OUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct Impl;
impl BenchRustHybrid for Impl {
    fn is_ready() -> bool {
        true
    }
    fn has_text() -> Result<bool, NvModStatus> {
        Ok(true)
    }
    fn add_i32(a: i32, b: i32) -> i32 {
        a.wrapping_add(b)
    }
    fn str_in(s: &str) -> u32 {
        s.len() as u32
    }
    fn set_str_out(s: &str) {
        *STR_OUT.lock().unwrap() = s.to_owned();
    }
    fn str_out() -> String {
        STR_OUT.lock().unwrap().clone()
    }
    fn bytes_in(b: &[u8]) -> u32 {
        b.len() as u32
    }
    fn set_bytes_out(b: &[u8]) {
        *BYTES_OUT.lock().unwrap() = b.to_vec();
    }
    fn bytes_out() -> Vec<u8> {
        BYTES_OUT.lock().unwrap().clone()
    }
    fn opt_str_in(s: Option<String>) -> u32 {
        s.map_or(u32::MAX, |s| s.len() as u32)
    }
    fn opt_str_none() -> Option<String> {
        None
    }
    fn echo_pod(p: BenchPod) -> BenchPod {
        p
    }
}
hybrid_bench::export_bench_rust_direct!(Impl);
