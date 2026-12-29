# Multi-stage Dockerfile for building and running xbasic64 on Linux
# (x86-64 and aarch64). Includes gcc and libc headers in the runtime image so
# both ahead-of-time compilation (`xbasic64 prog.bas`) and in-memory execution
# (`xbasic64 run prog.bas`) work inside the container.
FROM ubuntu:24.04 AS builder

ARG RUST_TOOLCHAIN=1.96.0
ENV DEBIAN_FRONTEND=noninteractive \
    RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:$PATH

RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates \
      curl \
      gcc \
      libc6-dev \
    && rm -rf /var/lib/apt/lists/* \
    && curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
      | sh -s -- -y --profile minimal --default-toolchain "${RUST_TOOLCHAIN}"

WORKDIR /src
COPY . .
RUN cargo build --release --locked

FROM ubuntu:24.04 AS runtime

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
      gcc \
      libc6-dev \
    && rm -rf /var/lib/apt/lists/*

LABEL org.opencontainers.image.title="xbasic64" \
      org.opencontainers.image.description="Native BASIC compiler (x86-64, aarch64) targeting 1980s-era BASIC dialects" \
      org.opencontainers.image.source="https://github.com/jgarzik/xbasic64" \
      org.opencontainers.image.licenses="MIT"

COPY --from=builder /src/target/release/xbasic64 /usr/local/bin/xbasic64
COPY --from=builder /src/LICENSE /usr/share/licenses/xbasic64/LICENSE
COPY --from=builder /src/README.md /usr/share/doc/xbasic64/README.md
COPY --from=builder /src/LANGREF.md /usr/share/doc/xbasic64/LANGREF.md
RUN mkdir -p /work && chown ubuntu:ubuntu /work

USER ubuntu
WORKDIR /work
ENTRYPOINT ["/usr/local/bin/xbasic64"]
