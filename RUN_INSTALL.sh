#!/usr/bin/env bash
cd "$(dirname "$(readlink -f "$0")")"
exec bash ./install.sh "$@"
