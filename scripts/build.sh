#!/bin/sh
# Usage: ./scripts/build.sh [cargo build options], e.g. --release
set -eu
script_dir="$(cd "$(dirname "$0")" && pwd)"
cd "$script_dir/.."
exec cargo build --locked "$@"
