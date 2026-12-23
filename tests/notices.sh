#!/usr/bin/env bash
set -euo pipefail
file=THIRD_PARTY_NOTICES.txt
workflow=.github/workflows/release.yml
grep 'tar -czf' "$workflow" | grep -q "$file"
grep 'Compress-Archive' "$workflow" | grep -q "$file"
grep -q -- "--example notices -- --check $file" "$workflow"
cargo run --locked --example notices -- --check "$file"
stale=$(mktemp)
trap 'rm -f "$stale"' EXIT
sed '1d' "$file" > "$stale"
if cargo run --locked --example notices -- --check "$stale"; then
    echo "stale notices accepted" >&2
    exit 1
fi
for needle in 'aws-lc-sys' 'webpki-roots' 'CDLA-Permissive-2.0' 'Permission is hereby granted' 'Copyright' 'Redistribution and use' 'yaml-rust2'; do
    grep -q "$needle" "$file"
done
