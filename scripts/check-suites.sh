# shellcheck shell=bash
# Toolchain detection helpers and `suite_*` definitions for `scripts/check-all.sh` (sourced; it
# owns `REPO_ROOT`, `BUILD_ROOT`, `OS_NAME`, `CMAKE_GEN_ARGS`, `CARGO_TARGET_ROOT`, the dylib paths,
# and `run_suite`).

# shellcheck source=scripts/cmake-configure.sh
source "$REPO_ROOT/scripts/cmake-configure.sh"

# shellcheck source=scripts/suites/detect.sh
source "$REPO_ROOT/scripts/suites/detect.sh"
# shellcheck source=scripts/suites/rust.sh
source "$REPO_ROOT/scripts/suites/rust.sh"
# shellcheck source=scripts/suites/web.sh
source "$REPO_ROOT/scripts/suites/web.sh"
# shellcheck source=scripts/suites/apple.sh
source "$REPO_ROOT/scripts/suites/apple.sh"
# shellcheck source=scripts/suites/desktop.sh
source "$REPO_ROOT/scripts/suites/desktop.sh"
# shellcheck source=scripts/suites/mobile.sh
source "$REPO_ROOT/scripts/suites/mobile.sh"
# shellcheck source=scripts/suites/host-kits.sh
source "$REPO_ROOT/scripts/suites/host-kits.sh"
