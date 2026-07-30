FROM debian:bookworm-slim

# Debian/glibc base — produces a portable linux binary when we build --release
# later. Build deps are scoped to what the Rust toolchain + hawkshaw's crates
# actually pull in: libgit2-sys (the only native dep, since git2 is built with
# default-features off) compiles bundled libgit2 via the cc crate and probes
# for a system copy via pkg-config first.
RUN apt-get update && apt-get upgrade -y && \
  apt-get install -y --no-install-recommends \
    ca-certificates curl git \
    gcc libc-dev pkg-config make \
    ripgrep jq vim \
    tzdata \
  && rm -rf /var/lib/apt/lists/*

# Timezone
ENV TZ=UTC
RUN ln -snf /usr/share/zoneinfo/$TZ /etc/localtime && echo $TZ > /etc/timezone

# Builder user
RUN groupadd builder \
  && useradd -m -d /builder -g builder -s /bin/bash builder

USER builder
WORKDIR /builder
RUN mkdir -p /builder/.local/bin
ENV PATH=/builder/.local/bin/:$PATH
ENV USE_BUILTIN_RIPGREP=0

# Claude Code CLI
RUN curl -fsSL https://claude.ai/install.sh | bash

# hawkshaw, via the canonical install URL (301 to the script on GitHub), with
# the binary pinned to a release tag so a rebuild can't silently move it. The
# script verifies the tarball's SHA-256 and installs to /builder/.local/bin,
# which is already on PATH.
RUN curl -fsSL https://slobodan.me/hawkshaw/install.sh | VERSION=0.1.0 sh

# Rust toolchain pinned to 1.96.0 (rustc + cargo). rustup auto-detects the host
# arch, so this covers both the arm64 and amd64 bases. --no-modify-path because
# cargo's bin dir is put on PATH explicitly below — the rustup shell-rc edit
# wouldn't apply to non-interactive build/CI layers anyway.
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
  | sh -s -- -y --default-toolchain 1.96.0 --profile default --no-modify-path
ENV PATH=/builder/.cargo/bin:$PATH

ENTRYPOINT /bin/bash

