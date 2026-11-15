#!/usr/bin/env bash
# SPDX-License-Identifier: FSL-1.1-Apache-2.0
# Salivo Independent Verification Script for Linux Environments
set -euo pipefail

echo "============================================================"
echo " Salivo Independent Test Suite Verification (Linux)"
echo "============================================================"

# Check if Docker is available for hermetic verification
if command -v docker &> /dev/null; then
    echo "Docker detected. Launching isolated container verification..."
    docker build -t salivo-verify .
    docker run --rm salivo-verify
    echo "Verification complete: All suites passed in isolated Linux container."
    exit 0
fi

# Native verification if cargo & rustc are present
if command -v cargo &> /dev/null && command -v rustc &> /dev/null; then
    echo "Rust toolchain detected natively:"
    rustc --version
    cargo --version
    
    echo "Running Stage 35.2 Integration Suite..."
    cargo test -p salivo_cli --test stage_35_2_rich_string_primitives_formatting_suite
    
    echo "Running Full Workspace Test Suite..."
    cargo test --workspace
    
    echo "Verification complete: 100% test pass rate."
    exit 0
fi

echo "ERROR: Neither Docker nor cargo/rustc was found in the environment."
echo "Please either install Docker ('docker build -t salivo .') or install Rust ('curl --proto =https --tlsv1.2 -sSf https://sh.rustup.rs | sh')."
exit 1
