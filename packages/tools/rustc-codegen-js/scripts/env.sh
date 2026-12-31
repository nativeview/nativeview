# Sourced by every script in this directory: where things are.
#
#   root       this package (packages/tools/rustc-codegen-js). The examples, build/ and the
#              `--remap-path-prefix` that keeps `#[track_caller]` locations in expected output
#              independent of the checkout all hang off it.
#   repo_root  the native-view-engine repository, whose rust-toolchain.toml pins the nightly and
#              whose Cargo workspace builds the backend.
#   channel    that pinned nightly, named explicitly so a script works from any cwd (a
#              rust-toolchain.toml only applies inside the directory tree that holds it).
#   dylib      the backend, as `cargo build --profile codegen-js -p nativeview-rustc-codegen-js`
#              leaves it in the workspace target directory.

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
repo_root=$(cd -- "$root/../../.." && pwd)

channel=$(sed -n 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\(.*\)".*/\1/p' \
	"$repo_root/rust-toolchain.toml" | head -n 1)
if [ -z "$channel" ]; then
	echo "env.sh: no toolchain channel in $repo_root/rust-toolchain.toml" >&2
	exit 1
fi

# The profile the backend is built with (root Cargo.toml): optimized, since it compiles all of
# `core`, but without LTO so a backend edit relinks quickly.
backend_profile=codegen-js
case "$(uname -s)" in
Darwin) dylib_ext=dylib ;;
*) dylib_ext=so ;;
esac
dylib="${CARGO_TARGET_DIR:-$repo_root/target}/$backend_profile/librustc_codegen_js.$dylib_ext"

# The runtime shim: runtime/*.js, concatenated in this order into one plain script that every
# compiled program runs after. Rebuilt whenever a fragment is newer than it; written to a
# temporary name first so a concurrent run never reads half a file.
shim_parts=(core struct_views pointer erasure runs casts addr_views addr_state addr_linear addrs text heap host hmap linear linear_views wbg wbg_bind)
shim="$root/build/shim.js"
assemble_shim() {
	local part stale=0
	[ -f "$shim" ] || stale=1
	for part in "${shim_parts[@]}"; do
		[ "$root/runtime/$part.js" -nt "$shim" ] && stale=1
	done
	[ "$stale" -eq 1 ] || return 0
	mkdir -p "$root/build"
	local tmp="$shim.$$"
	for part in "${shim_parts[@]}"; do
		cat "$root/runtime/$part.js"
		echo
	done >"$tmp"
	mv -f "$tmp" "$shim"
}
assemble_shim
