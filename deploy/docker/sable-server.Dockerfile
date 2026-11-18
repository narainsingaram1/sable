# syntax=docker/dockerfile:1.7
# sable-server: Rust runtime + headless Chromium.
FROM rust:1.92-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release -p sable-server && cp target/release/sable-server /sable-server

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends chromium fonts-liberation ca-certificates tini \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --create-home --uid 10001 sable
COPY --from=build /sable-server /usr/local/bin/sable-server
USER sable
ENV SABLE_CHROME=/usr/bin/chromium \
    # Chrome's own sandbox needs user namespaces that the default container
    # seccomp profile blocks; isolation comes from the container / pod
    # sandbox instead (see infra/: AKS runs these on a sandboxed node pool).
    SABLE_CHROME_ARGS="--no-sandbox --disable-gpu" \
    RUST_LOG=info
EXPOSE 7400
HEALTHCHECK --interval=15s --timeout=3s CMD ["/bin/bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/7400 && printf 'GET /healthz HTTP/1.0\\r\\n\\r\\n' >&3 && grep -q 200 <&3"]
ENTRYPOINT ["/usr/bin/tini", "--", "sable-server", "--host", "0.0.0.0", "--port", "7400"]
