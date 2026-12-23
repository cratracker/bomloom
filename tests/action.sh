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

# Simulate Git Bash resolving GNU link before MSVC, including a second PATH alias.
gnu="$tmp/Git Bash/usr/bin"
msvc="$tmp/Visual Studio/bin"
mkdir -p "$gnu" "$msvc"
ln -s "$gnu" "$tmp/alias"
printf '#!/bin/sh\nexit 1\n' > "$gnu/link.exe"
printf '#!/bin/sh\nexit 0\n' > "$msvc/link.exe"
cp "$msvc/link.exe" "$msvc/cl.exe"
cat > "$tmp/cygpath" <<'STUB'
#!/bin/sh
printf '%s\n' "$2"
STUB
chmod +x "$gnu/link.exe" "$msvc/"*.exe "$tmp/cygpath"
cat > "$tmp/cargo" <<'STUB'
#!/usr/bin/env bash
set -eu
if [[ -n ${CALLER_SECRET:-}${RUSTC_WRAPPER:-}${GH_TOKEN:-}${GITHUB_OUTPUT:-}${INPUT_PATH:-}${CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER:-}${RUSTFLAGS:-} ]]; then
    echo "caller environment leaked on Windows" >&2
    exit 1
fi
link.exe || { echo "GNU link won on the build PATH" >&2; exit 1; }
test "$(printenv 'ProgramFiles(x86)')" = "$TMP/Program Files (x86)"
test "$ProgramData" = "$TMP/ProgramData"
test "$ProgramFiles" = "$TMP/Program Files"
mkdir -p build/release
printf '#!/usr/bin/env bash\nexit 0\n' > build/release/bomloom.exe
chmod +x build/release/bomloom.exe
STUB
export GITHUB_OUTPUT="$tmp/windows-output"
export RUNNER_OS=Windows SYSTEMROOT="$tmp/Windows" USERPROFILE="$HOME" TEMP="$tmp" TMP="$tmp"
export ProgramData="$tmp/ProgramData" ProgramFiles="$tmp/Program Files"
export RUSTFLAGS=untrusted CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=untrusted
export PATH="$gnu:$tmp/alias:$msvc:$PATH"
sed '1,/^      run: |/d;s/^        //' action.yml | env "ProgramFiles(x86)=$tmp/Program Files (x86)" bash
test -x "$gnu/link.exe"
grep -q '^file=.*sbom.json' "$GITHUB_OUTPUT"
