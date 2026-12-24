# Cross-compile a native host for x86_64 Windows with MinGW-w64 GCC (e.g. Homebrew / apt
# `mingw-w64`) from macOS or Linux. Catches GCC-only diagnostics (`-Wdangling-reference`, …) the
# MSVC Windows CI job never sees.
#
#   cmake -S hosts/windows-shell -B build/windows-mingw -G Ninja \
#     -DCMAKE_TOOLCHAIN_FILE=cxx/cmake/toolchains/mingw-w64-x86_64.cmake
#
# `libnv_runtime` and the UIA cdylib are built by Cargo for `x86_64-pc-windows-gnu`
# (`rustup target add x86_64-pc-windows-gnu`).

set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR x86_64)

# Debian / Ubuntu ship `-posix` and `-win32` thread-model variants; prefer `-posix` when present.
find_program(CMAKE_C_COMPILER NAMES x86_64-w64-mingw32-gcc-posix x86_64-w64-mingw32-gcc REQUIRED)
find_program(CMAKE_CXX_COMPILER NAMES x86_64-w64-mingw32-g++-posix x86_64-w64-mingw32-g++ REQUIRED)
find_program(CMAKE_RC_COMPILER NAMES x86_64-w64-mingw32-windres REQUIRED)

# The C99 `printf` family: msvcrt's knows no `%zu`. In C, GCC checks its built-in declarations
# against msvcrt whatever the header says, so they are off there.
set(CMAKE_C_FLAGS_INIT "-D__USE_MINGW_ANSI_STDIO=1 -fno-builtin-printf -fno-builtin-fprintf -fno-builtin-snprintf")
set(CMAKE_CXX_FLAGS_INIT -D__USE_MINGW_ANSI_STDIO=1)

set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)

set(NV_RUNTIME_CARGO_TARGET x86_64-pc-windows-gnu CACHE STRING "Rust target for libnv_runtime")
