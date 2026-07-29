#!/bin/sh
# install.sh — install the hawkshaw binary from GitHub Releases.
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/stojanovic/hawkshaw/main/install.sh | sh
#
# (That URL always resolves, even before the first release is tagged. A
# release-pinned form also works once tags exist:
#   https://github.com/stojanovic/hawkshaw/releases/download/vX.Y.Z/install.sh )
#
# Overrides (environment variables):
#   VERSION   release tag to install, e.g. "0.1.0" (default: latest release)
#   PREFIX    installation root; the binary lands in "$PREFIX/bin"
#             (default: ~/.local, or /usr/local when running as root)
#
# Security: the script downloads the release's checksums.txt from the same
# GitHub release as the binary and verifies the SHA-256 of the tarball before
# installing anything. It fails closed: any mismatch, missing tool, or
# unsupported platform aborts the install with a non-zero exit.

set -eu

REPO="stojanovic/hawkshaw"
BINARY="hawkshaw"

info()  { printf '%s\n' "==> $*"; }
warn()  { printf '%s\n' "warning: $*" >&2; }
fatal() { printf '%s\n' "error: $*" >&2; exit 1; }

need() {
  command -v "$1" >/dev/null 2>&1 || fatal "required tool not found: $1"
}

# --- platform detection ------------------------------------------------------

detect_target() {
  os=$(uname -s)
  arch=$(uname -m)

  case "$os" in
    Linux)  os_part="unknown-linux-gnu" ;;
    Darwin) os_part="apple-darwin" ;;
    *)      fatal "unsupported operating system: $os (want Linux or macOS)" ;;
  esac

  case "$arch" in
    x86_64 | amd64)   arch_part="x86_64" ;;
    arm64 | aarch64)  arch_part="aarch64" ;;
    *)                fatal "unsupported architecture: $arch (want x86_64 or arm64/aarch64)" ;;
  esac

  printf '%s\n' "${arch_part}-${os_part}"
}

# --- version resolution ------------------------------------------------------

resolve_version() {
  if [ -n "${VERSION:-}" ]; then
    # Accept with or without the leading "v"; tags are "vX.Y.Z".
    printf '%s\n' "${VERSION#v}"
    return
  fi

  # Follow the /releases/latest redirect to learn the tag. No JSON parsing,
  # no extra tool dependency: the redirect Location ends in the tag.
  url="https://github.com/${REPO}/releases/latest"
  location=$(curl -fsSL -o /dev/null -w '%{url_effective}' "$url") \
    || fatal "could not resolve the latest release of ${REPO}"
  tag=${location##*/}
  case "$tag" in
    v*.*.*) printf '%s\n' "${tag#v}" ;;
    *)      fatal "unexpected latest-release tag: $tag" ;;
  esac
}

# --- install -----------------------------------------------------------------

main() {
  need curl
  need tar
  need uname
  need awk

  target=$(detect_target)
  version=$(resolve_version)
  tag="v${version}"

  if [ -n "${PREFIX:-}" ]; then
    prefix=${PREFIX%/}
  elif [ "$(id -u)" -eq 0 ]; then
    prefix=/usr/local
  else
    prefix="$HOME/.local"
  fi
  bin_dir="${prefix}/bin"

  base="https://github.com/${REPO}/releases/download/${tag}"
  tarball="${BINARY}-${target}.tar.gz"

  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT INT TERM

  info "installing ${BINARY} ${tag} (${target}) to ${bin_dir}"

  curl -fsSL -o "${tmp}/${tarball}" "${base}/${tarball}" \
    || fatal "download failed: ${base}/${tarball} (does release ${tag} have a ${target} build?)"
  curl -fsSL -o "${tmp}/checksums.txt" "${base}/checksums.txt" \
    || fatal "download failed: ${base}/checksums.txt"

  # Verify the tarball against the release checksums. Both artifacts come
  # from the same GitHub release, so one trust anchor covers both.
  expected=$(awk -v f="$tarball" '$2 == f { print $1 }' "${tmp}/checksums.txt")
  [ -n "$expected" ] || fatal "no checksum for ${tarball} in checksums.txt"

  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "${tmp}/${tarball}" | awk '{ print $1 }')
  elif command -v shasum >/dev/null 2>&1; then
    actual=$(shasum -a 256 "${tmp}/${tarball}" | awk '{ print $1 }')
  else
    fatal "no SHA-256 tool found (want sha256sum or shasum)"
  fi

  [ "$actual" = "$expected" ] \
    || fatal "checksum mismatch for ${tarball}: expected ${expected}, got ${actual} — refusing to install"
  info "checksum verified (sha256: ${actual})"

  tar xzf "${tmp}/${tarball}" -C "$tmp"
  [ -f "${tmp}/${BINARY}" ] || fatal "archive did not contain ${BINARY}"

  mkdir -p "$bin_dir"
  # Install via a temp file + atomic rename, so a running hawkshaw never sees
  # a half-written binary.
  cp "${tmp}/${BINARY}" "${bin_dir}/.${BINARY}.tmp.$$"
  chmod 755 "${bin_dir}/.${BINARY}.tmp.$$"
  mv "${bin_dir}/.${BINARY}.tmp.$$" "${bin_dir}/${BINARY}"

  info "installed ${bin_dir}/${BINARY}"
  "${bin_dir}/${BINARY}" --version >/dev/null 2>&1 \
    || warn "installed binary did not run — check that ${target} matches this machine"

  case ":$PATH:" in
    *":${bin_dir}:"*) ;;
    *) warn "${bin_dir} is not on your PATH — add it to use hawkshaw" ;;
  esac
}

main "$@"
