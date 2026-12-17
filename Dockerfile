# syntax=docker/dockerfile:1.7

# ---------- Frontend ----------
# Node major = frontend/.nvmrc.
FROM node:22-trixie-slim AS frontend
WORKDIR /app/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci
COPY frontend/ ./
RUN npm run build

# ---------- Backend ----------
# Keep the tag equal to rust-toolchain.toml's channel.
FROM rust:1.100.1-trixie AS builder
ENV CARGO_BUILD_JOBS=4
WORKDIR /app
COPY Cargo.toml Cargo.lock rust-toolchain.toml build.rs ./
COPY src/ ./src/
# rust-embed bakes frontend/dist into the release binary.
COPY --from=frontend /app/frontend/dist ./frontend/dist
# Cache mounts keep the crate registry and target/ between builds, so only changed crates
# recompile. They are not part of the layer: the binary is copied out of target/ in this step.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked --bin analysis \
 && cp target/release/analysis /usr/local/bin/analysis

# ---------- Runtime ----------
FROM debian:trixie-slim AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin analysis
COPY --from=builder /usr/local/bin/analysis /usr/local/bin/analysis
USER 10001
ENV ANALYSIS__LISTEN=0.0.0.0:3000
EXPOSE 3000
ENTRYPOINT ["analysis"]
CMD ["serve"]
