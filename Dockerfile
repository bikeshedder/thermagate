#
# Stage 1: Build the frontend
#
# Not alpine: @solidjs/compiler has no musl binary, and its wasm fallback
# fails under bun
FROM docker.io/oven/bun:1.4.5-slim AS frontend

RUN \
    apt-get update && \
    apt-get install -y --no-install-recommends git ca-certificates && \
    rm -rf /var/lib/apt/lists/*

WORKDIR /repo

# Kiesel UI isn't on npm yet: the frontend links ../kiesel and uses its built lib/
RUN \
    git clone --depth 1 https://github.com/bikeshedder/kiesel.git kiesel && \
    cd kiesel && \
    bun install --frozen-lockfile && \
    bun run build:lib

COPY frontend/package.json frontend/bun.lock ./frontend/
RUN cd frontend && bun install --frozen-lockfile
COPY frontend ./frontend
RUN cd frontend && bun run build

#
# Stage 2: Build the sources
#
FROM docker.io/library/rust:1.100-alpine AS build

RUN apk add musl-dev

WORKDIR /repo

# Only build the dependencies
COPY Cargo.toml Cargo.lock ./
RUN \
    mkdir /repo/src && \
    echo 'fn main() {}' > /repo/src/main.rs && \
    cargo build --release && \
    rm -Rvf /repo/src

# Build the rest of the code; data/ and frontend/dist are embedded
COPY data ./data
COPY --from=frontend /repo/frontend/dist ./frontend/dist
COPY src ./src
RUN \
     cargo install --frozen --offline --root /build --path .

#
# Stage 3: Copy the binaries into a slim container
#
FROM docker.io/library/alpine AS rt
COPY --from=build /build/bin/* /bin/

# config.toml and the database (history.path) are relative to /data
WORKDIR /data
VOLUME /data

CMD ["/bin/thermagate", "config.toml", "gateway"]
