# The workspace image: every cargo command of this project runs in it.
# The Rust version is the one in rust-toolchain.toml.
FROM rust:1.101.0-slim-trixie@sha256:80ef3a39857119e38e07dec5b547e64e0834a0454a94786fd3b4addf82d18f97

# The crate web-push needs pkg-config and libssl-dev to build.
RUN apt-get update \
    && apt-get install -y --no-install-recommends default-mysql-client make pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add rustfmt clippy llvm-tools-preview \
    && cargo install cargo-llvm-cov --version 0.9.4 --locked \
    && rm -rf /usr/local/cargo/registry

# The folder of the cargo registry is a volume, so it belongs to the user.
RUN useradd --uid 1000 --create-home dev \
    && mkdir /usr/local/cargo/registry \
    && chown dev:dev /usr/local/cargo/registry

# The tests of one file run one after the other.
ENV RUST_TEST_THREADS=1
USER dev
WORKDIR /workspace
