#!/bin/sh
# make secrets: writes secrets/, the SQL of the MySQL users and env/dev.env.
# The generator is the server itself, run in the workspace container. A second run keeps every secret.
# Both calls run with the number of the user who calls make, so the files belong to that user.
set -eu
user="$(id -u):$(id -g)"
# The build runs code of foreign packages, so it does not get the real folders.
docker compose run --rm --user "$user" workspace \
    cargo build --locked -p app --bin barpraza-server
docker compose run --rm --user "$user" \
    --volume ./secrets:/workspace/secrets \
    --volume ./docker/mysql:/workspace/docker/mysql \
    workspace target/debug/barpraza-server secrets
