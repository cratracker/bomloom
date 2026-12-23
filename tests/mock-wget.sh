#!/bin/sh
set -eu
case " $* " in
    *" --max-redirect=0 "*) ;;
    *) exit 2 ;;
esac
while [ "$1" != -O ]; do shift; done
printf '%s\n' "$3" >> "$MOCK_LOG"
name=${3##*/}
case "$3" in
    https://github.com/cratracker/bomloom/releases/latest/download/*)
        printf '  HTTP/1.1 302 Found\n  Location: %s://assets.example/%s\n' "$MOCK_SCHEME" "$name" >&2
        exit 8 ;;
    https://assets.example/*) cp "$MOCK_RELEASE/$name" "$2" ;;
    *) exit 1 ;;
esac
