# syntax=docker/dockerfile:1.7

# ---------- Frontend ----------
# Node major = frontend/.nvmrc.
FROM node:22-trixie-slim AS frontend
WORKDIR /app/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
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
RUN cargo build --release --locked --bin analysis

# ---------- Runtime ----------
FROM debian:trixie-slim AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin analysis
COPY --from=builder /app/target/release/analysis /usr/local/bin/analysis
USER 10001
ENV ANALYSIS__LISTEN=0.0.0.0:3000
EXPOSE 3000
ENTRYPOINT ["analysis"]
CMD ["serve"]
