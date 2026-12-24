#!/usr/bin/env bash
# Double-click / run this to update Morpheus (incremental build).
cd "$(dirname "$(readlink -f "$0")")"
exec bash ./install.sh "$@"
