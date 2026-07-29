# Dev container

An optional Docker image for working on hawkshaw without installing a Rust
toolchain on your host. It is a Debian bookworm base with rustc/cargo 1.96.0,
git, ripgrep, jq, vim, and the Claude Code CLI preinstalled. Nothing in the
project requires it; `cargo build` on the host works just as well.

All commands below run on the **host**, from the `devtools` directory.

## Build the image

```sh
cd devtools
make docker-image
```

The image is tagged `hawkshaw` and built for `linux/arm64` by default.
Override either with a variable:

```sh
make docker-image DOCKER_PLATFORM=linux/amd64 DOCKER_IMAGE_NAME=hawkshaw-dev
```

## Open a shell

```sh
cd devtools
make shell
```

This mounts the repository root at `/workspace` and drops you into bash there.
Build and test with the usual cargo commands, as described in
[CONTRIBUTING.md](../CONTRIBUTING.md):

```sh
cargo build
cargo test
```

To start Claude Code, type `claude`. The CLI cannot open a browser from inside
the container, so copy the login URL to your host browser and paste the code
back.

## Attach a second session

To get another shell in the already-running container:

```sh
cd devtools
make attach
```

## Root shell

For installing extra system packages inside a throwaway container:

```sh
cd devtools
make root
```
