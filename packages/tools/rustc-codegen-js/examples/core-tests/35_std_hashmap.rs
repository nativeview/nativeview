//! Full `std` crate (no `#![no_std]`): `std::collections::{HashMap, HashSet}` (real `hashbrown`
//! over the hybrid linear heap), `std::sync::{Mutex, OnceLock}`, `thread_local!`, and `Debug`.

#![no_main]

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

unsafe extern "C" {
    fn js_log_i32(x: i32);
    fn js_log_str(s: &str);
}

fn print_i32(x: i32) {
    unsafe { js_log_i32(x) }
}

fn print_str(s: &str) {
    unsafe { js_log_str(s) }
}

static GLOBAL_CFG: OnceLock<String> = OnceLock::new();
static COUNTER: Mutex<i32> = Mutex::new(10);

thread_local! {
    static LOCAL_ACC: RefCell<i32> = const { RefCell::new(100) };
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    // 1. std::collections::HashMap (real hashbrown!)
    let mut map: HashMap<String, i32> = HashMap::new();
    for i in 0..20 {
        map.insert(format!("k{i}"), i * 3);
    }
    print_i32(map.len() as i32);
    print_i32(*map.get("k0").unwrap());
    print_i32(*map.get("k7").unwrap());
    print_i32(*map.get("k19").unwrap());
    map.remove("k7");
    print_i32(map.contains_key("k7") as i32);
    print_i32(map.len() as i32);

    // 2. std::collections::HashSet
    let mut set: HashSet<i32> = HashSet::new();
    for x in [5, 10, 5, 20, 10, 30] {
        set.insert(x);
    }
    print_i32(set.len() as i32);
    print_i32(set.contains(&20) as i32);

    // 3. OnceLock, Mutex, thread_local!
    let cfg = GLOBAL_CFG.get_or_init(|| String::from("ready"));
    print_str(cfg);
    {
        let mut g = COUNTER.lock().unwrap();
        *g += 5;
        print_i32(*g);
    }
    LOCAL_ACC.with(|c| {
        *c.borrow_mut() += 23;
        print_i32(*c.borrow());
    });
}
