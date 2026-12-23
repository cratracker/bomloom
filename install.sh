#!/bin/sh
# Keep the entire installation in one command when piped into sh.
(
    set -eu
    fail() { printf 'bomloom: %s\n' "$*" >&2; exit 1; }

    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64|Linux-amd64) target=x86_64-unknown-linux-musl ;;
        Linux-aarch64|Linux-arm64) target=aarch64-unknown-linux-musl ;;
        Darwin-x86_64) target=x86_64-apple-darwin ;;
        Darwin-arm64|Darwin-aarch64) target=aarch64-apple-darwin ;;
        *) fail 'Unsupported OS or architecture' ;;
    esac
    archive="bomloom-$target.tar.gz"
    base=https://github.com/cratracker/bomloom/releases
    # Tests can only substitute a local directory, never another download host.
    case ${BOMLOOM_TEST_BASE_URL:-} in
        '') ;;
        file:///*) base=$BOMLOOM_TEST_BASE_URL ;;
        *) fail 'Expected a local file URL for testing' ;;
    esac
    version=${BOMLOOM_VERSION:-latest}
    case "$version" in
        latest) url="$base/latest/download" ;;
        *[!A-Za-z0-9._-]*) fail 'Invalid release tag' ;;
        v[0-9]*) url="$base/download/$version" ;;
        [0-9]*) url="$base/download/v$version" ;;
        *) fail 'Expected a version such as v0.1.0' ;;
    esac

    wget_https() {
        # GNU wget's --https-only applies to recursive downloads. Inspect each
        # redirect ourselves, refusing relative URLs and ambiguous responses.
        next=$1
        hops=0
        while [ "$hops" -le 5 ]; do
            case "$next" in https://?*) ;; *) fail 'Refusing non-HTTPS redirect' ;; esac
            if LC_ALL=C wget --no-config --no-hsts --quiet --server-response \
                --secure-protocol=TLSv1_2 --max-redirect=0 -O "$2" "$next" 2>"$work/headers"; then
                return 0
            else
                [ "$?" -eq 8 ] || fail 'Download failed. Use curl or GNU wget with TLS support'
            fi
            next=$(awk '
                $1 ~ /^HTTP\// { status = $2; count = 0 }
                tolower($1) == "location:" { count++; location = $2; fields = NF }
                END {
                    if (status !~ /^30[12378]$/ || count != 1 || fields != 2) exit 1
                    print location
                }
            ' "$work/headers") || fail 'Download failed or invalid redirect'
            hops=$((hops + 1))
        done
        fail 'Too many redirects'
    }

    download() {
        case "$url" in
            file://*) cp "${url#file://}/$1" "$work/$1" ;;
            https://*)
                if command -v curl >/dev/null 2>&1; then
                    curl -qfsSL --tlsv1.2 --proto '=https' --proto-redir '=https' -o "$work/$1" "$url/$1"
                elif command -v wget >/dev/null 2>&1; then
                    wget_https "$url/$1" "$work/$1"
                else
                    fail 'Install curl or wget first'
                fi ;;
        esac
    }

    dir=${BOMLOOM_INSTALL_DIR:-"$HOME/.local/bin"}
    case "$dir" in /*) ;; *) dir="$PWD/$dir" ;; esac
    mkdir -p "$dir"
    work=$(mktemp -d "$dir/.bomloom.XXXXXXXX")
    trap 'rm -rf "$work"' EXIT
    trap 'exit 1' HUP INT TERM
    if [ -n "${BOMLOOM_PINNED_SUMS:-}" ]; then
        printf '%s\n' "$BOMLOOM_PINNED_SUMS" > "$work/SHA256SUMS"
    else
        download SHA256SUMS
    fi
    download "$archive"

    expected=$(awk -v name="$archive" '
        $2 == name { count++; hash = $1; if (NF != 2) bad = 1 }
        END {
            if (count != 1 || bad || length(hash) != 64 || hash !~ /^[0-9a-f]+$/) exit 1
            print hash
        }
    ' "$work/SHA256SUMS") || fail "Missing or invalid checksum for $archive"
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum < "$work/$archive")
    elif command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 < "$work/$archive")
    else
        fail 'Install sha256sum or shasum first'
    fi
    [ "${actual%% *}" = "$expected" ] || fail "SHA-256 mismatch for $archive"

    # Stream only the binary into a regular file. Ignore paths and modes in the tar.
    tar -xzOf "$work/$archive" bomloom > "$work/bomloom"
    [ -s "$work/bomloom" ] || fail 'Empty binary'
    chmod 755 "$work/bomloom"
    [ ! -d "$dir/bomloom" ] || fail "Directory exists at $dir/bomloom"
    mv -f "$work/bomloom" "$dir/bomloom"
    printf 'Installed %s\n' "$dir/bomloom"
    case ":$PATH:" in
        *":$dir:"*) ;;
        *) printf 'Add %s to your PATH to run bomloom.\n' "$dir" ;;
    esac
)
