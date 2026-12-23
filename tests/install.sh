#!/bin/sh
set -eu
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
export HOME="$root/home" BOMLOOM_TEST_BASE_URL="file://$root"
unset BOMLOOM_INSTALL_DIR BOMLOOM_VERSION BOMLOOM_PINNED_SUMS
case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) target=aarch64-apple-darwin ;;
    Darwin-x86_64) target=x86_64-apple-darwin ;;
    Linux-x86_64) target=x86_64-unknown-linux-musl ;;
    Linux-aarch64) target=aarch64-unknown-linux-musl ;;
    *) exit 1 ;;
esac
archive="bomloom-$target.tar.gz"
release="$root/latest/download"
mkdir -p "$release" "$root/download"
printf 'test binary\n' > "$root/bomloom"
tar -czf "$release/$archive" -C "$root" bomloom
(
    cd "$release"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$archive"
    else
        shasum -a 256 "$archive"
    fi
) > "$release/SHA256SUMS"
sh < install.sh
test -x "$HOME/.local/bin/bomloom"
cmp "$root/bomloom" "$HOME/.local/bin/bomloom"

# Exercise the wget-only path without a network or a system curl on PATH.
(
    unset BOMLOOM_TEST_BASE_URL
    mkdir "$root/tools"
    for tool in uname mkdir mktemp awk cp tar gzip chmod mv rm sha256sum shasum; do
        if command -v "$tool" >/dev/null 2>&1; then
            ln -s "$(command -v "$tool")" "$root/tools/$tool"
        fi
    done
    cp tests/mock-wget.sh "$root/tools/wget"
    chmod +x "$root/tools/wget"
    export MOCK_RELEASE="$release" MOCK_LOG="$root/requests" MOCK_SCHEME=https
    PATH="$root/tools" /bin/sh install.sh
    cmp "$root/bomloom" "$HOME/.local/bin/bomloom"
    test "$(wc -l < "$MOCK_LOG")" -eq 4
    : > "$MOCK_LOG"
    MOCK_SCHEME=http
    if PATH="$root/tools" /bin/sh install.sh; then exit 1; fi
    test "$(wc -l < "$MOCK_LOG")" -eq 1
)

export BOMLOOM_VERSION=v0.1.0 BOMLOOM_INSTALL_DIR="$root/custom bin"
mv "$release" "$root/download/v0.1.0"
release="$root/download/v0.1.0"
sh install.sh
cmp "$root/bomloom" "$BOMLOOM_INSTALL_DIR/bomloom"
printf 'previous version\n' > "$BOMLOOM_INSTALL_DIR/bomloom"
reject() {
    if sh install.sh; then echo 'Expected install failure' >&2; exit 1; fi
    test "$(cat "$BOMLOOM_INSTALL_DIR/bomloom")" = 'previous version'
}
mv "$release/SHA256SUMS" "$root/good"
reject
export BOMLOOM_PINNED_SUMS
BOMLOOM_PINNED_SUMS=$(cat "$root/good")
sh install.sh
cmp "$root/bomloom" "$BOMLOOM_INSTALL_DIR/bomloom"
printf 'previous version\n' > "$BOMLOOM_INSTALL_DIR/bomloom"
cp "$root/good" "$release/SHA256SUMS"
BOMLOOM_PINNED_SUMS="invalid  $archive"
reject
BOMLOOM_PINNED_SUMS=$(printf '%064d  %s' 0 "$archive")
reject
unset BOMLOOM_PINNED_SUMS
printf 'invalid  %s\n' "$archive" > "$release/SHA256SUMS"
reject
cat "$root/good" "$root/good" > "$release/SHA256SUMS"
reject
mv "$root/good" "$release/SHA256SUMS"
printf 'tampered\n' >> "$release/$archive"
reject
