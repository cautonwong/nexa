#!/usr/bin/env bash
set -euo pipefail

echo "=== 1. Deterministic Architecture & Resource Gates (xtask) ==="
cargo xtask check-all

echo "=== 2. Full Workspace Unit & Integration Tests ==="
cargo test --workspace

echo "=== 3. Catalogue, UX Audit & MCP Manifest ==="
cargo run -p nexa-cli --quiet -- catalogue validate catalogue/nexa-apps.json
cargo run -p nexa-cli --quiet -- ux-audit
cargo run -p nexa-cli --quiet -- mcp-manifest > /dev/null

echo "=== 4. Headless App Smoke Checks ==="
cargo run -p nexa-meter-studio --quiet -- --headless --json > /dev/null
cargo run -p nexa-binary-inspector --quiet -- --headless --json > /dev/null
cargo run -p nexa-data-studio --quiet -- --headless --json > /dev/null
cargo run -p nexa-agent-mission-control --quiet -- --headless --json > /dev/null
cargo run -p nexa-mail --quiet -- --headless --json > /dev/null

echo "ALL_PR_GATES_PASSED"
