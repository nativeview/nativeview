
use batch_services::{BatchKvHybrid, BatchRecord};
use nativeview_abi::NvModStatus;

#[cfg(target_arch = "wasm32")]
nativeview_abi::export_wasm_direct_alloc!();

#[derive(Default)]
struct FastKv {
    counter: u64,
}
impl BatchKvHybrid for FastKv {
    fn put(&mut self, _key: &str, value: &[u8]) -> Result<(), NvModStatus> {
        self.counter = self.counter.wrapping_add(value.len() as u64);
        Ok(())
    }
    fn get(&mut self, _key: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
        self.counter = self.counter.wrapping_add(1);
        Ok(Some(vec![1, 2, 3, 4, 5, 6, 7, 8]))
    }
    fn inc_counter(&mut self, delta: u64) -> u64 {
        self.counter = self.counter.wrapping_add(delta);
        self.counter
    }
    fn sum_vec(&mut self, xs: Vec<u32>, fixed: [u16; 4]) -> u64 {
        xs.into_iter().map(u64::from).sum::<u64>() + fixed.into_iter().map(u64::from).sum::<u64>()
    }
    fn echo_record(&mut self, rec: BatchRecord) -> Result<BatchRecord, NvModStatus> {
        Ok(rec)
    }
    fn non_batch_ping(&mut self) -> u32 {
        self.counter as u32
    }
}
batch_services::export_batch_kv_direct!(FastKv);
