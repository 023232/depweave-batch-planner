#!/bin/sh
set -eu
here=$(CDPATH= cd -P "$(dirname "$0")" && pwd)
dest=${1:-/app}
cp "$here/overlay/src/plan.rs" "$dest/src/plan.rs"
cp "$here/overlay/tests/regression.rs" "$dest/tests/regression.rs"
