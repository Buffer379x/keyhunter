# syntax=docker/dockerfile:1
# Base images are pinned by tag and digest (SEC-10). To update: pick the new tag, `docker pull <tag>`, read the digest with
# `docker image inspect <tag> --format '{{index .RepoDigests 0}}'` and replace both here; Dependabot proposes the same.
FROM node:26.14.0-bookworm-slim@sha256:c54438ba7af5c051f986abcbd084d07111a0c442343f3c27941806a4dddcb57c AS frontend
WORKDIR /build/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY frontend/ ./
RUN npm run build

FROM rust:1.100.0-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94 AS backend
WORKDIR /build/backend
COPY backend/ ./
RUN --mount=type=cache,target=/usr/local/cargo/registry cargo build --release --locked \
    && mkdir -p /rootfs/app/frontend /rootfs/data /rootfs/config

# Distroless (SEC-05): glibc, CA certificates and the binary, no shell and no package manager. The start logic of the
# container (user checks, Unraid data preparation, privilege drop) is part of the binary: backend/src/container.rs.
FROM gcr.io/distroless/cc-debian13:latest@sha256:2ff50a5ca32d33e00b1889977ea63e1baec14ae20cc6e0d4eb7559cf788934a0 AS runtime
COPY --from=backend --chown=10001:10001 /rootfs/ /
COPY --from=backend /build/backend/target/release/keyhunter /app/keyhunter
COPY --from=frontend /build/frontend/dist/ /app/frontend/
ARG KEYHUNTER_BETA=0
ENV KEYHUNTER_BETA=$KEYHUNTER_BETA \
    KEYHUNTER_BIND=0.0.0.0:3000 \
    KEYHUNTER_DATA_DIR=/data \
    KEYHUNTER_FRONTEND_DIR=/app/frontend \
    RUST_LOG=keyhunter=info
USER 10001:10001
LABEL org.opencontainers.image.version="1.3.1" \
      org.opencontainers.image.source="https://github.com/Buffer379x/keyhunter" \
      org.opencontainers.image.title="KeyHunter"
WORKDIR /app
VOLUME ["/data"]
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s --retries=3 \
    CMD ["/app/keyhunter", "--health"]
ENTRYPOINT ["/app/keyhunter"]
