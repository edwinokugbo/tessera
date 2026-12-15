# syntax=docker/dockerfile:1.7
# Multi-stage static musl Rust build -> FROM scratch minimal image for Tessera (v1.0)
# Exposes:
#   - 8080: Thin Frontend Shell / Admin Manager / External REST API (/api/v1/*)
#   - 5433: Dedicated Headless PostgreSQL Wire Protocol (pgwire --db-port)

FROM rust:alpine AS builder
RUN apk add --no-cache build-base musl-dev pkgconfig
ENV RUSTFLAGS="-C target-feature=+crt-static"
WORKDIR /src

# Cache dependency compilation layer
COPY Cargo.toml Cargo.lock* LICENSE ./
RUN mkdir -p src && echo "fn main() {}" > src/main.rs && echo "" > src/lib.rs
RUN cargo build --release --bin tessera || true

# Copy full source & bundled starter packs / ERP templates
COPY src ./src
COPY packs ./packs
RUN touch src/main.rs src/lib.rs && cargo build --release --bin tessera

FROM scratch
LABEL org.opencontainers.image.title="Tessera — The Living Database" \
      org.opencontainers.image.description="Flexible at the surface. Hard at the core. Pure-Rust AI-first embedded ACID database." \
      org.opencontainers.image.licenses="Tessera-Source-Available-1.0"

COPY --from=builder /src/target/release/tessera /tessera
COPY --from=builder /src/packs /packs

WORKDIR /data
VOLUME ["/data"]
EXPOSE 8080 5433

ENTRYPOINT ["/tessera"]
CMD ["serve", "/data/tessera.tsr", "--host", "0.0.0.0", "--port", "8080"]
