#!/bin/sh
# Builds the replay verifier from typeslayer-core and puts it where the Cloud
# Function loads it. Run this whenever the game rules change (and bump
# RULES_VERSION in typeslayer-core/src/balance.rs), then redeploy.
set -eu
cd "$(dirname "$0")/.."
cargo build --release -p typeslayer-wasm --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/typeslayer_wasm.wasm server/functions/wasm/verifier.wasm
echo "wrote server/functions/wasm/verifier.wasm ($(wc -c < server/functions/wasm/verifier.wasm | tr -d ' ') bytes)"
