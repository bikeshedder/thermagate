FROM mcr.microsoft.com/devcontainers/base:debian-12
#RUN userdel ubuntu && usermod -u 1000 vscode

ARG NODE_VERSION=22.20.0
ARG RUST_VERSION=1.100.0

# Add extra APT repositories
#COPY apt/ /etc/apt/

# Include lld linker to improve build times either by using environment variable
# RUSTFLAGS="-C link-arg=-fuse-ld=lld" or with Cargo's configuration file (i.e see .cargo/config.toml).
RUN apt-get update && export DEBIAN_FRONTEND=noninteractive \
   && apt-get -y install clang lld pkg-config libudev-dev cmake ripgrep iputils-ping can-utils \
   && apt-get autoremove -y && apt-get clean -y

# Bun builds Kiesel UI (../kiesel), the frontend's component library
ARG BUN_VERSION=1.4.5
RUN apt-get update && apt-get -y install unzip && apt-get clean -y \
   && curl -fsSL https://bun.sh/install | BUN_INSTALL=/usr/local bash -s "bun-v${BUN_VERSION}"

USER vscode

#ENV HOME=/home/ubuntu
#ENV PATH=${PATH}:${HOME}/.node/bin:${HOME}/.cargo/bin:${HOME}/.local/bin

#RUN mkdir ${HOME}/.node && \
#    curl -fsSL https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-x64.tar.xz | \
#    tar -xJ -C ${HOME}/.node --strip-components 1

#RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- --default-toolchain $RUST_VERSION --no-modify-path -y

#RUN cargo install webwire-cli tokio-console
#RUN cargo install --locked cargo-outdated
#RUN cargo install cross
