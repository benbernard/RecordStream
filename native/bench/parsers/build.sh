#!/usr/bin/env bash
# Run in the repository root. Download benchmark-only dependencies into .cache.
set -euo pipefail
mkdir -p .cache/parser
cd .cache/parser
for file in simdjson.h simdjson.cpp; do
    [[ -s $file ]] || curl -fLsS "https://raw.githubusercontent.com/simdjson/simdjson/v5.6.0/singleheader/$file" -o "$file"
done
for file in yyjson.h yyjson.c; do
    [[ -s $file ]] || curl -fLsS "https://raw.githubusercontent.com/ibireme/yyjson/0.13.0/src/$file" -o "$file"
done
sha256sum -c ../../native/bench/parsers/SHA256SUMS
gcc -O3 -DNDEBUG -c yyjson.c
g++ -O3 -DNDEBUG -std=c++20 -pthread -c simdjson.cpp
g++ -O3 -DNDEBUG -std=c++20 -pthread -I. ../../native/bench/parsers/bench.cpp simdjson.o yyjson.o -o cpp
g++ -O3 -DNDEBUG -std=c++20 -pthread -I. ../../native/bench/parsers/reference.cpp simdjson.o -o simdjson
cd ../..
cargo build --release --locked --manifest-path native/bench/parsers/Cargo.toml
cp native/bench/parsers/target/release/recs-parser-bench .cache/parser/rust
