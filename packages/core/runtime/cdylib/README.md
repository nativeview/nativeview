# nativeview-runtime-cdylib

`libnv_runtime.{dylib,so,dll}`: the dynamically loaded `nativeview-runtime` C ABI. The crate only
re-exports every `#[no_mangle]` symbol of `nativeview-runtime` (`extern crate runtime;`).

Consumers: Flutter `dart:ffi`, JNI, and the native host test suites (`scripts/host-runtimes.sh`)
load it at run time. CMake and the CLI link the staticlib instead (`cargo rustc --crate-type staticlib`
on `nativeview-runtime`).

It is a leaf of its own because a cdylib file name carries no metadata hash: built from
`nativeview-runtime` itself, every cargo invocation with a different feature unification rewrote the
same `libnv_runtime.dylib` and rebuilt the runtime and all its dependents. Only invocations that name
this package write the file. Logic, tests and benchmarks live in `nativeview-runtime`.
