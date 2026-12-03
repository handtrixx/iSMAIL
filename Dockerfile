# iSMAIL fat image (goal 3): one static binary in scratch, no runtime deps.
# TLS roots are embedded (rustls + webpki-roots), so no ca-certificates needed.
# The Leptos wasm UI is built in the "ui" stage, post-processed with
# wasm-bindgen, and embedded via include_bytes! (feature ui, on by default).
# Build on the homelab host (no docker socket in the sandbox):
#   docker build -t ismail:0.6.0 --build-arg VERSION=0.6.0 \
#     --build-arg REVISION=$(git rev-parse HEAD) .

# stage 1: wasm UI. WBG (wasm-bindgen CLI) must match the locked wasm-bindgen
# crate version - the guard below fails the build if they drift.
FROM rust:1.99.1-slim-bookworm AS ui
ARG WBG=0.2.130
# curl is NOT in this slim image (verified host build 2026-12-03: "curl: not found")
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends curl && rm -rf /var/lib/apt/lists/*
RUN rustup target add wasm32-unknown-unknown
WORKDIR /s
COPY Cargo.toml Cargo.lock ./
COPY ui/Cargo.toml ui/
COPY ui/src ui/src
# the root package manifest must parse even though only ui is built here
COPY src ./src
RUN cargo build -p ismail-ui --target wasm32-unknown-unknown --release
RUN grep -A1 'name = "wasm-bindgen"' Cargo.lock | grep -q "version = \"$WBG\"" \
 && curl -sL "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$WBG/wasm-bindgen-$WBG-x86_64-unknown-linux-musl.tar.gz" \
    | tar xz \
 && "wasm-bindgen-$WBG-x86_64-unknown-linux-musl/wasm-bindgen" \
      target/wasm32-unknown-unknown/release/ismail_ui.wasm --target web --out-dir wasm

# stage 2: main binary (musl static). -p ismail: the ui member is wasm-only.
FROM rust:1.99.1-slim-bookworm AS build
RUN apt-get update \
 && apt-get install -y --no-install-recommends musl-tools \
 && rm -rf /var/lib/apt/lists/* \
 && rustup target add x86_64-unknown-linux-musl
WORKDIR /s
COPY Cargo.toml Cargo.lock ./
COPY ui/Cargo.toml ui/
COPY ui/src ui/src
COPY src ./src
COPY static ./static
COPY spec ./spec
COPY --from=ui /s/wasm ./wasm
RUN cargo build --release -p ismail --target x86_64-unknown-linux-musl

FROM scratch
ARG VERSION=dev
ARG REVISION=unknown
LABEL org.opencontainers.image.title="iSMAIL" \
      org.opencontainers.image.description="imapsync-compatible mail sync: CLI, web API, UI and scheduler in one static binary" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${REVISION}" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later" \
      org.opencontainers.image.source="https://github.com/handtrixx/iSMAIL"
COPY --from=build /s/target/x86_64-unknown-linux-musl/release/ismail /ismail
EXPOSE 8120
USER 65534:65534
# entrypoint args are pure imapsync CLI plus the iSMAIL extensions
# (--serve --listen --apitokenfile --schedulefile)
ENTRYPOINT ["/ismail"]
