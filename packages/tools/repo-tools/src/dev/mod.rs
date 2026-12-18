//! Developer-loop helpers: worktree target seeding, wasm post-processing, the WASI P2 serve E2E
//! and the gate's build-root lock.

pub mod affected;
#[cfg(unix)]
pub mod seed;
pub mod spec_crates;
pub mod wasip2_e2e;
#[cfg(feature = "web-pack")]
pub mod wasm_pack;
pub mod wasm_sort;

/// Takes an exclusive, non-blocking `flock(2)` on the inherited descriptor `fd`. The lock belongs
/// to the open file description the calling shell shares (`exec 9>>file`), so it stays held after
/// this process exits, until the shell and every child holding the descriptor are gone; the kernel
/// drops it however they end, so it never goes stale. Status: true when acquired; always false
/// without `flock(2)` (Windows), where callers build in a private temp dir.
#[cfg(unix)]
pub fn lock_fd(fd: i32) -> bool {
    // SAFETY: flock only reads the descriptor number; an invalid one returns -1 (EBADF).
    unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) == 0 }
}

#[cfg(not(unix))]
pub fn lock_fd(_fd: i32) -> bool {
    false
}
