# hawkshaw — a focused, side-by-side git hunk-review TUI.
#
# Multi-stage build: a Rust toolchain compiles a static-ish release binary,
# which is copied into a minimal Debian runtime. No Cloudflare/Node/etc. — this
# is a single Rust CLI.
#
# Build:  docker build -t hawkshaw .
# Run  :  docker run --rm -it -v "$PWD:/repo" --user "$(id -u):$(id -g)" hawkshaw
#         (it is an interactive TUI, so -it is required; mount the repo to
#          review; --user keeps any files it stages owned by you, not root)

# ---- Builder ---------------------------------------------------------------
# Pinned to the toolchain the project is tested on (CI tracks stable).
FROM rust:1.96-bookworm AS builder

# git2 vendors libgit2 and builds it from source, which needs cmake + a C
# toolchain (gcc/make/perl ship in the rust image). pkg-config lets libz-sys
# locate system zlib.
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Compile the dependency tree first against stub sources so that editing the
# application source does not rebuild every crate (Docker layer cache).
COPY Cargo.toml Cargo.lock ./
RUN mkdir src \
    && echo 'fn main() {}' > src/main.rs \
    && echo '// stub' > src/lib.rs \
    && cargo build --release \
    && rm -rf src

# Real sources, then the actual binary.
COPY src ./src
RUN cargo build --release --bin hawkshaw

# ---- Runtime ---------------------------------------------------------------
FROM debian:bookworm-slim AS runtime

# libgit2 is statically vendored; the binary only links zlib dynamically.
RUN apt-get update \
    && apt-get install -y --no-install-recommends zlib1g \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/hawkshaw /usr/local/bin/hawkshaw

# Mount the git working tree you want to review here.
WORKDIR /repo
ENTRYPOINT ["hawkshaw"]
