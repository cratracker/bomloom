#!/usr/bin/env bash
# Exercise the exact source-build step with a stand-in for Cargo.
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export GITHUB_WORKSPACE="$PWD" GITHUB_ACTION_PATH="$PWD" RUNNER_TEMP="$tmp" RUNNER_OS=Linux
export MODE=generate INPUT_PATH=Cargo.lock FORMAT='' MIN_SCORE=0 FIXED_DATE='' BUILD=true
export GITHUB_OUTPUT="$tmp/output" GITHUB_STEP_SUMMARY="$tmp/summary"
export CALLER_SECRET=confidential RUSTC_WRAPPER=untrusted GH_TOKEN=fake
export PATH="$tmp:$PATH"
cat > "$tmp/cargo" <<'STUB'
#!/usr/bin/env bash
set -eu
if [[ -n ${CALLER_SECRET:-}${RUSTC_WRAPPER:-}${GH_TOKEN:-}${GITHUB_OUTPUT:-} ]]; then
    echo "caller environment leaked" >&2
    exit 1
fi
test -n "$HOME" && test -n "$CARGO_HOME" && test -n "$RUSTUP_HOME"
mkdir -p build/release
printf '#!/usr/bin/env bash\nexit 0\n' > build/release/bomloom
chmod +x build/release/bomloom
STUB
chmod +x "$tmp/cargo"
sed '1,/^      run: |/d;s/^        //' action.yml | bash
grep -q '^file=' "$GITHUB_OUTPUT"
