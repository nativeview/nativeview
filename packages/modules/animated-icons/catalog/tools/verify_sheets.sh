#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../../../../.." && pwd)"
cd "$ROOT_DIR"
heavy --short -- cargo run --locked -p nativeview-animated-icons --example verify_signature_sheets
