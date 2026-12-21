# Build stage for the Rust server
FROM rust:1.100.1-slim-bookworm@sha256:47145dcd375f5f2a29b245a79009b5a341c6001cf42e9bff5f5e5ab9f4abf16a AS builder

# Install build dependencies
# curl is required by utoipa-swagger-ui's build script to download Swagger UI
RUN apt-get update && apt-get install -y \
    pkg-config \
    curl \
    --no-install-recommends \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Copy the workspace manifest plus the crates the server needs. The workspace
# members are a crates/* glob, so only the copied crates are part of the build.
COPY Cargo.toml ./Cargo.toml
COPY Cargo.lock ./
COPY crates/rustatio-core ./crates/rustatio-core
COPY crates/rustatio-server ./crates/rustatio-server
COPY crates/rustatio-mcp ./crates/rustatio-mcp
COPY crates/rustatio-watch ./crates/rustatio-watch

# Copy the pre-built UI
COPY ui/dist ./ui/dist

# Build the server with embedded UI
RUN cargo build --release -p rustatio-server

# Runtime stage
FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c

# Install runtime dependencies
RUN apt-get update && apt-get install -y \
    ca-certificates \
    curl \
    gosu \
    --no-install-recommends \
    && rm -rf /var/lib/apt/lists/*

# Create non-root user (will be modified at runtime via PUID/PGID)
RUN groupadd -g 1000 rustatio && useradd -u 1000 -g rustatio rustatio

WORKDIR /app

# Copy the built binary and entrypoint
COPY --from=builder /app/target/release/rustatio-server /app/rustatio-server
COPY scripts/entrypoint.sh /app/entrypoint.sh
RUN chmod +x /app/entrypoint.sh

# Create data directory and set permissions
RUN mkdir -p /data && chown -R rustatio:rustatio /app /data

# Set environment variables (can be overridden at runtime)
ENV PORT=8080
ENV RUSTATIO_CONTAINER=1
ENV RUST_LOG=info
ENV DATA_DIR=/data
# Watch folder is auto-detected: enabled only if WATCH_DIR exists (mounted volume)
ENV WATCH_DIR=/torrents
# WATCH_ENABLED is intentionally unset to enable auto-detection
ENV WATCH_AUTO_START=false
# PUID/PGID for permission handling (LinuxServer.io style)
# Override these to match your host user's UID/GID for mounted volumes
ENV PUID=1000
ENV PGID=1000

# Expose default port
EXPOSE 8080

# Health check
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD ["sh", "-c", "curl -f \"http://localhost:${PORT}/health\" || exit 1"]

# Use entrypoint for PUID/PGID handling
ENTRYPOINT ["/app/entrypoint.sh"]
CMD ["/app/rustatio-server"]
