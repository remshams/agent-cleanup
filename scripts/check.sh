#!/bin/sh
# Every required check. Pass --mutants to also run the mutation tests for all code.
set -eu
cd "$(dirname "$0")/.."

cargo fmt --check
cargo clippy --quiet --locked --all-targets -- -D warnings
cargo machete
# Runs the tests too.
cargo llvm-cov --quiet --locked --lcov --output-path target/lcov.info
cargo crap --lcov target/lcov.info --summary
if [ "${1:-}" = --mutants ]; then cargo mutants; fi
