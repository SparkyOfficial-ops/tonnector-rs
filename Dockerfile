# Stage 1: Build pure-Rust static binary (zero OpenSSL / C++ FFI)
FROM rust:1.83-alpine AS builder
WORKDIR /app

RUN apk add --no-cache musl-dev

COPY Cargo.toml ./
COPY crates ./crates
COPY web ./web

RUN cargo build --release --bin tonnector --no-default-features

# Stage 2: Minimal distroless runtime (< 15 MB)
FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=builder /app/target/release/tonnector /usr/local/bin/tonnector

EXPOSE 8080
ENV TONNECTOR_HOST=0.0.0.0
ENV TONNECTOR_PORT=8080

ENTRYPOINT ["/usr/local/bin/tonnector", "--headless"]
