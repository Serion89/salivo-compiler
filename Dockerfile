# Multi-stage reproducible verification container for Salivo
FROM debian:bookworm-slim

# Install system build dependencies, LLVM 16, Clang, and Curl
RUN apt-get update && apt-get install -y --no-install-recommends \
    curl \
    build-essential \
    pkg-config \
    libssl-dev \
    llvm-16-dev \
    libpolly-16-dev \
    clang-16 \
    lld-16 \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# Install Rust stable toolchain
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
ENV PATH="/root/.cargo/bin:${PATH}"
ENV LLVM_SYS_160_PREFIX="/usr/lib/llvm-16"

WORKDIR /salivo

# Copy repository source files
COPY . .

# Build release binaries and run the complete test suite
CMD ["sh", "-c", "cargo test -p salivo_cli --test stage_35_2_rich_string_primitives_formatting_suite && cargo test --workspace"]
