# Multi-stage build producing one small runtime image containing all binaries.
# Build from the repository root:
#   docker build -f deployment/docker/Dockerfile -t seo-intelligence .
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bins \
 && mkdir -p /out \
 && cp target/release/seo-api target/release/seo-worker target/release/seo-scheduler target/release/seo-cli /out/

# Distroless: glibc, CA certificates and a non-root user; no shell or package manager.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/ /usr/local/bin/
USER nonroot
EXPOSE 8080
ENV SEO_LOG_FORMAT=json
CMD ["seo-api"]
