#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != Darwin ]]; then
    printf 'This script requires macOS.\n' >&2
    exit 1
fi

if ! command -v brew >/dev/null 2>&1; then
    printf 'Install Homebrew from https://brew.sh/ and rerun this script.\n' >&2
    exit 1
fi

brew_prefix="$(brew --prefix)"
opencv_prefix="$(brew --prefix opencv)"
pkg_config="${brew_prefix}/bin/pkg-config"

set --
if [[ ! -x "$pkg_config" ]]; then
    set -- "$@" pkgconf
fi
if [[ ! -f "${opencv_prefix}/lib/pkgconfig/opencv5.pc" &&
      ! -f "${opencv_prefix}/lib/pkgconfig/opencv4.pc" ]]; then
    set -- "$@" opencv
fi

if (( $# > 0 )); then
    brew install "$@"
fi

export PKG_CONFIG_PATH="${opencv_prefix}/lib/pkgconfig${PKG_CONFIG_PATH:+:${PKG_CONFIG_PATH}}"

for module in opencv5 opencv4; do
    if [[ -f "${opencv_prefix}/lib/pkgconfig/${module}.pc" ]] && "$pkg_config" --exists "$module"; then
        opencv_version="$("$pkg_config" --modversion "$module")"
        pkgconfig_dir="$("$pkg_config" --variable=pcfiledir "$module")"
        printf 'OpenCV version: %s (%s)\n' "$opencv_version" "$module"
        printf 'OpenCV pkg-config directory: %s\n' "$pkgconfig_dir"
        exit 0
    fi
done

printf 'No usable OpenCV pkg-config module found under %s.\n' "$opencv_prefix" >&2
exit 1
