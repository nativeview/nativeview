#!/usr/bin/env bash
#
# Runs the runtime suite under every emission flag mode, and reports one table.
#
#     ./scripts/matrix.sh
#
# `G2-CHECKLIST.md`'s last structural finding is that this did not exist: "The 9
# flag modes are not encoded anywhere. There is no CI file, no Makefile and no
# matrix script in the spike ... A verdict claiming '46/46 across 9 modes' is
# claiming the result of nine manual invocations. Either write the matrix script
# or say it is manual." This is the script, so the claim is now a command
# somebody can run.
#
# # Why the modes are what they are
#
# One mode per INDEPENDENT decision the emitter makes, plus the default. Each
# changes the shape of the emitted JavaScript without changing what it means, so
# every one of them has to produce a program that behaves identically. A mode
# that only changes comments is still here: a comment writer that runs off the
# end of a statement run is a real defect, and it is invisible in any other mode.
#
# # The sysroot, and why the last line of this script matters
#
# `build/sysroot/.js-args` records the flags the sysroot was built with, and the
# framework's staleness check refuses a demo-app build whose sysroot disagrees
# with the flags it wants. A matrix run leaves the sysroot at whatever mode ran
# last, so this script ALWAYS finishes by restoring the default. Wave 5 hit this
# from the other side -- a demo-app build failed with `found "js-names=mangled",
# wanted ""` -- and the fix was to re-run the default by hand, which is a step
# nobody should have to remember.

set -uo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" &>/dev/null && pwd)
# shellcheck source=env.sh
. "$script_dir/env.sh"

# name:flags:rustc flags:node flags. No flags at all is the default mode. What the MIR optimizer
# leaves over is a mode of its own, because it merges, reorders and drops the casts and borrows
# the emitter reads types off; an engine without a compiler (iOS) runs the same programs.
modes=(
	"default:"
	"jitless:::--jitless"
	"inline-mir::-Zinline-mir"
	"opt-level-3::-Zinline-mir -Copt-level=3:--jitless"
	"opt-level-s::-Copt-level=s"
	"trampoline:js-structure=trampoline"
	"queue-off:js-queue=off"
	"switch-flat:js-switch=flat"
	"scoped-lets:js-scoped-lets"
	"line-comments:js-line-comments"
	"source-map:js-source-map=on"
	"minify:js-minify=on"
	"minify-jitless:js-minify=on::--jitless"
	"minify-esm:js-minify=on js-modules=esm::--jitless"
	"minify-locals:js-minify=locals"
	"names-mangled:js-names=mangled"
)

printf '%s\n' "==> flag-mode matrix, ${#modes[@]} modes"

results=()
failures=0
for entry in "${modes[@]}"; do
	IFS=: read -r name flags rustc_flags node_flags <<<"$entry"
	printf '\n==> mode %s (%s)\n' "$name" "$(echo ${flags:-<default>} ${rustc_flags:-} ${node_flags:-})"

	log="$root/build/logs/matrix-$name.log"
	JS_EXTRA_ARGS="$flags" JS_RUSTC_ARGS="${rustc_flags:-}" NODE_OPTIONS="${node_flags:-}" \
		"$script_dir/test.sh" >"$log" 2>&1
	status=$?

	line=$(grep -Eo '[0-9]+/[0-9]+ passed' "$log" | tail -1)
	passed=${line%%/*}
	total=$(printf '%s' "$line" | sed 's|.*/||; s| passed||')

	verdict="PASS"
	if [ "$status" -ne 0 ] || [ "$passed" != "$total" ]; then
		verdict="FAIL"
		failures=$((failures + 1))
	fi

	results+=("$name|$verdict|${line:-no result}|$log")
done

# Always leave the sysroot on the default flags: see the header.
printf '\n==> restoring the sysroot to the default flags\n'
JS_EXTRA_ARGS='' "$script_dir/test.sh" >"$root/build/logs/matrix-restore.log" 2>&1
restore=$?

printf '\n================================================================\n'
printf '%-16s %-8s %-16s\n' "MODE" "RESULT" "COUNT"
printf -- '----------------------------------------------------------------\n'
for row in "${results[@]}"; do
	IFS='|' read -r name verdict count _ <<<"$row"
	printf '%-16s %-8s %-16s\n' "$name" "$verdict" "$count"
done
printf -- '----------------------------------------------------------------\n'
if [ "$restore" -ne 0 ]; then
	printf 'the sysroot restore run FAILED; build/sysroot/.js-args may be stale\n'
	failures=$((failures + 1))
fi
printf '%s\n' "$((${#modes[@]} - failures))/${#modes[@]} modes as expected"
printf '================================================================\n'

exit $((failures == 0 ? 0 : 1))
