#!/bin/sh
# make up: makes the secrets, starts the stack, waits until it is healthy and makes the buckets.
# make up only=infra starts it without the server and its migrations.
set -eu
"$(dirname "$0")/secrets.sh"
services=""
if [ "${only:-}" = infra ]; then
    services="caddy mysql seaweedfs mailpit lgtm"
fi
# Not quoted: each word is one service, and no word means all of them.
docker compose up -d --build --wait $services
docker compose run --rm seaweedfs-init
