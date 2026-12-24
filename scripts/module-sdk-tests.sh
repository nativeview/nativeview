#!/usr/bin/env bash
# Runs convention-discovered multi-language module SDK client tests and compiled examples under
# `packages/modules/<cap>/`.
#
# Usage:
#   scripts/module-sdk-tests.sh [--lang cxx|swift|java|dart|ts|all] --all
#   scripts/module-sdk-tests.sh [--lang cxx|swift|java|dart|ts|all] --files <path>...
#   scripts/module-sdk-tests.sh [--lang cxx|swift|java|dart|ts|all] <cap>...
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HOST_RT_ROOT="$REPO_ROOT"
# shellcheck source=scripts/lib/module-sdk-tests.sh
source "$REPO_ROOT/scripts/lib/module-sdk-tests.sh"

usage() {
  echo "usage: scripts/module-sdk-tests.sh [--lang cxx|swift|java|dart|ts|all] (--all | --files <path>... | <cap>...)" >&2
  exit 2
}

filter_lang="all"
if [ "${1:-}" = "--lang" ]; then
  [ "$#" -ge 2 ] || usage
  filter_lang="$2"
  shift 2
fi

[ "$#" -gt 0 ] || usage

# Per-language capability lists (space-delimited for bash 3.2 compatibility on macOS).
caps_cxx=""
caps_swift=""
caps_java=""
caps_dart=""
caps_ts=""

add_lang_cap() {
  local lang="$1" cap="$2" cur=""
  [ -n "$cap" ] || return 0
  _msdk_cap_dir "$cap" >/dev/null 2>&1 || return 0
  if [ "$filter_lang" != "all" ] && [ "$filter_lang" != "$lang" ]; then
    return 0
  fi
  case "$lang" in
    cxx) cur="$caps_cxx" ;;
    swift) cur="$caps_swift" ;;
    java) cur="$caps_java" ;;
    dart) cur="$caps_dart" ;;
    ts) cur="$caps_ts" ;;
    *) return 0 ;;
  esac
  case " $cur " in
    *" $cap "*) return 0 ;;
  esac
  case "$lang" in
    cxx) caps_cxx="${caps_cxx:+$caps_cxx }$cap" ;;
    swift) caps_swift="${caps_swift:+$caps_swift }$cap" ;;
    java) caps_java="${caps_java:+$caps_java }$cap" ;;
    dart) caps_dart="${caps_dart:+$caps_dart }$cap" ;;
    ts) caps_ts="${caps_ts:+$caps_ts }$cap" ;;
  esac
}

add_all_langs_cap() {
  local cap="$1"
  add_lang_cap cxx "$cap"
  add_lang_cap swift "$cap"
  add_lang_cap java "$cap"
  add_lang_cap dart "$cap"
  add_lang_cap ts "$cap"
}

case "$1" in
  --all)
    [ "$#" -eq 1 ] || usage
    while IFS= read -r cap; do
      add_all_langs_cap "$cap"
    done < <(_msdk_caps)
    ;;
  --files)
    shift
    [ "$#" -gt 0 ] || usage
    _msdk_load_metadata
    for raw in "$@"; do
      rel="${raw#"$REPO_ROOT"/}"
      rel="${rel#./}"
      while IFS="$(printf '\t')" read -r _pkg crate_rel cap _is_spec; do
        case "$rel" in
          "$crate_rel"/*)
            sub="${rel#"$crate_rel"/}"
            case "$sub" in
              src/spec.rs|src/schema/*|build.rs|Cargo.toml)
                add_all_langs_cap "$cap"
                ;;
              cxx/*|CMakeLists.txt|examples/cpp/*)
                add_lang_cap cxx "$cap"
                ;;
              apple/*|Package.swift|examples/swift/*)
                add_lang_cap swift "$cap"
                ;;
              android/*|examples/kotlin/*)
                add_lang_cap java "$cap"
                ;;
              dart/*|examples/dart/*)
                add_lang_cap dart "$cap"
                ;;
              js/*|ts/*|web/*|examples/typescript/*)
                add_lang_cap ts "$cap"
                ;;
            esac
            break
            ;;
        esac
      done <<< "$_MSDK_META_ROWS"
    done
    ;;
  -*)
    usage
    ;;
  *)
    for cap in "$@"; do
      if ! _msdk_cap_dir "$cap" >/dev/null 2>&1; then
        echo "error: unknown SDK crate '$cap'" >&2
        exit 2
      fi
      add_all_langs_cap "$cap"
    done
    ;;
esac

if [ -z "$caps_cxx$caps_swift$caps_java$caps_dart$caps_ts" ]; then
  exit 0
fi

if [ -z "${BUILD_ROOT:-}" ]; then
  BUILD_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/nv-module-sdk-tests.XXXXXX")"
  trap 'rm -rf "$BUILD_ROOT"' EXIT
fi

run_if_available() {
  local lang="$1" tool="$2"
  shift 2
  if ! command -v "$tool" >/dev/null 2>&1; then
    if [ "${NV_HOST_RUNTIMES_OPTIONAL:-0}" = "1" ]; then
      echo "note: skipping module-sdk:$lang ('$tool' not on PATH)"
      return 0
    fi
    echo "error: module-sdk:$lang needs '$tool'" >&2
    return 1
  fi
  "$@"
}

failed=()
run_stage() {
  local name="$1"; shift
  local rc=0
  "$@" || rc=$?
  [ "$rc" -eq 0 ] || failed+=("$name (exit $rc)")
}

if [ -n "$caps_cxx" ]; then
  # shellcheck disable=SC2086
  run_stage "cxx" run_if_available cxx "${CXX:-c++}" module_sdk_run_cxx $caps_cxx
fi
if [ -n "$caps_swift" ]; then
  # shellcheck disable=SC2086
  run_stage "swift" run_if_available swift swift module_sdk_run_swift $caps_swift
fi
if [ -n "$caps_java" ]; then
  # shellcheck disable=SC2086
  run_stage "java" run_if_available java javac module_sdk_run_java $caps_java
fi
if [ -n "$caps_dart" ]; then
  rm -rf "$BUILD_ROOT/dart-ws" # a reused build dir would test the copy of an earlier run
  # shellcheck disable=SC2086
  run_stage "dart" run_if_available dart dart module_sdk_run_dart "$BUILD_ROOT/dart-ws" $caps_dart
fi
if [ -n "$caps_ts" ]; then
  # shellcheck disable=SC2086
  run_stage "ts" run_if_available ts node module_sdk_run_ts $caps_ts
fi

if [ "${#failed[@]}" -gt 0 ]; then
  printf '[module-sdk] %d failed stage(s):\n' "${#failed[@]}" >&2
  printf '  - %s\n' "${failed[@]}" >&2
  exit 1
fi
