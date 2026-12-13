# syntax=docker/dockerfile:1.29.0@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183
FROM rust:slim-trixie@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578

RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates clang cmake lld llvm nasm ninja-build \
    && rm -rf /var/lib/apt/lists/*

ARG RUST_VERSION
RUN rustup toolchain install "$RUST_VERSION" --profile minimal --component clippy,rustfmt,llvm-tools-preview \
        --target x86_64-pc-windows-msvc \
    && rustup default "$RUST_VERSION" \
    && cargo install cargo-xwin --version 0.25.0

ENV XWIN_CACHE_DIR=/cache/xwin \
    XWIN_ACCEPT_LICENSE=true
ENV XWIN_VERSION=17 \
    XWIN_SDK_VERSION=10.0.26100 \
    XWIN_CRT_VERSION=14.44.17.14
