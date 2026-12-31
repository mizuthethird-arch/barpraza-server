# The workspace image: every cargo command of this project runs in it.
# The Rust version is the one in rust-toolchain.toml.
FROM rust:1.101.0-slim-trixie@sha256:80ef3a39857119e38e07dec5b547e64e0834a0454a94786fd3b4addf82d18f97

# The crate web-push needs pkg-config and libssl-dev to build.
RUN apt-get update \
    && apt-get install -y --no-install-recommends git make pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*

# The lock files of cargo go away again: they belong to root, and with them cargo audit cannot
# load the list of packages that were taken back.
RUN rustup component add rustfmt clippy llvm-tools-preview \
    && cargo install cargo-llvm-cov --version 0.9.4 --locked \
    && rm -rf /usr/local/cargo/registry /usr/local/cargo/.package-cache* /usr/local/cargo/.global-cache

# The leak scan and the check of the packages: finished programs, by digest and checksum.
COPY --from=ghcr.io/gitleaks/gitleaks@sha256:c00b6bd0aeb3071cbcb79009cb16a60dd9e0a7c60e2be9ab65d25e6bc8abbb7f \
    /usr/bin/gitleaks /usr/local/bin/gitleaks
ADD --checksum=sha256:4f01c74ed84b2dffd0b1d37012a62cdf2a92c96e25bdf8eec7fcc0d4d3eb7811 \
    https://github.com/rustsec/rustsec/releases/download/cargo-audit%2Fv0.23.0/cargo-audit-x86_64-unknown-linux-musl-v0.23.0.tgz \
    /tmp/cargo-audit.tgz
RUN tar -xzf /tmp/cargo-audit.tgz -C /usr/local/bin --strip-components=1 --no-same-owner \
        cargo-audit-x86_64-unknown-linux-musl-v0.23.0/cargo-audit \
    && rm /tmp/cargo-audit.tgz

# The folder of the cargo registry is a volume. Every user may write to it, because make
# starts the container with the number of the user of the machine.
RUN useradd --uid 1000 --create-home dev \
    && mkdir /usr/local/cargo/registry \
    && chown dev:dev /usr/local/cargo/registry \
    && chmod a+rwx /usr/local/cargo/registry

# The tests of one file run one after the other.
ENV RUST_TEST_THREADS=1
USER dev
WORKDIR /workspace
