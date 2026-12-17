#!/usr/bin/env bash
#
# Builds the rustc_codegen_js backend dylib and prints its path.
#
#   scripts/build.sh [extra cargo args...]
#
# The backend is a member of the repository's Cargo workspace and builds with the toolchain the
# repository's rust-toolchain.toml pins (it carries the `rustc-dev` component the backend links
# against). Only the backend package is built, with the `codegen-js` profile (see env.sh).

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=env.sh
. "$script_dir/env.sh"

cd "$repo_root"
cargo "+$channel" build --profile "$backend_profile" -p nativeview-rustc-codegen-js "$@" >&2

if [ ! -f "$dylib" ]; then
	echo "build.sh: cargo succeeded but $dylib is missing" >&2
	echo "build.sh: check that backend/Cargo.toml sets crate-type = [\"dylib\"]" >&2
	exit 1
fi

echo "$dylib"
