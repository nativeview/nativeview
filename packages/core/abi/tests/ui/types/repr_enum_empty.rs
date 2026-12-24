// Alone, because the order of the two errors among those of other enums is not fixed.
use nativeview_abi::ReprEnum;

#[repr(u8)]
#[derive(ReprEnum)]
enum EmptyEnum {}

fn main() {}
