# iSMAIL fat image (goal 3): one static binary in scratch, no runtime deps.
# TLS roots are embedded (rustls + webpki-roots), so no ca-certificates needed.
# Build on the homelab host (no docker socket in the sandbox):
#   docker build -t ismail:0.4.0 .

FROM rust:1.99.1-slim-bookworm AS build
RUN apt-get update \
 && apt-get install -y --no-install-recommends musl-tools \
 && rm -rf /var/lib/apt/lists/* \
 && rustup target add x86_64-unknown-linux-musl
WORKDIR /s
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY static ./static
COPY spec ./spec
RUN cargo build --release --target x86_64-unknown-linux-musl

FROM scratch
COPY --from=build /s/target/x86_64-unknown-linux-musl/release/ismail /ismail
EXPOSE 8120
USER 65534:65534
# entrypoint args are pure imapsync CLI plus the iSMAIL extensions
# (--serve --listen --apitokenfile --schedulefile)
ENTRYPOINT ["/ismail"]
