//! Linking generated C and C++ against a Rust `staticlib` with the compiler the target's `rustc` works
//! with.

use std::process::Command;

/// The C++ driver. On Windows `c++` is the one of MinGW, which cannot link what an MSVC `rustc` built.
pub fn cxx() -> Command {
    Command::new(if cfg!(windows) { "clang++" } else { "c++" })
}

/// Address and undefined-behavior checks, fatal on the first finding. The runtimes Clang needs for
/// them on Windows clash with the debug C runtime; the same drivers run checked on Linux and macOS.
pub const SANITIZE: &[&str] = if cfg!(windows) {
    &[]
} else {
    &["-fsanitize=address,undefined", "-fno-sanitize-recover=all"]
};

/// Code for a shared library; MSVC targets have no other and reject the flag.
pub const PIC: &[&str] = if cfg!(windows) { &[] } else { &["-fPIC"] };

/// Adds the system libraries the Rust standard library in a `staticlib` needs. After the library.
pub fn link_rust_std(cmd: &mut Command) {
    cmd.args::<&[&str], _>(if cfg!(target_os = "linux") {
        &["-lpthread", "-ldl", "-lm"]
    } else if cfg!(target_os = "macos") {
        &["-framework", "Security", "-framework", "CoreFoundation"]
    } else if cfg!(windows) {
        &["-lws2_32", "-luserenv", "-lntdll", "-ldbghelp", "-lkernel32", "-ladvapi32", "-lbcrypt"]
    } else {
        &[]
    });
}
