#!/usr/bin/env bash
# Runs every command of the file $1, also after one of them has failed, and fails at the end if any did.
# The shell of a CI step: `shell: bash scripts/keep-going.sh {0}`.
failed=()
trap 'failed+=("$BASH_COMMAND")' ERR
eval "$(cat "$1")
:"
trap - ERR
for command in "${failed[@]}"; do
  echo "::error::failed: $command"
done
exit $((${#failed[@]} > 0))
