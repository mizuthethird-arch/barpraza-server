#!/bin/sh
# make up only=infra: makes the secrets, starts the stack without the server and its migrations,
# waits until it is healthy and makes the buckets.
set -eu
only="${only:-}"
if [ -z "$only" ]; then
    echo "The server comes with T030: make up only=infra starts the rest." >&2
    exit 1
fi
if [ "$only" != infra ]; then
    echo "make up does not know only=$only: the right word is make up only=infra." >&2
    exit 1
fi
"$(dirname "$0")/secrets.sh"
docker compose up -d --wait caddy mysql seaweedfs mailpit lgtm
docker compose run --rm seaweedfs-init
