#!/bin/sh
# make secrets: writes secrets/, the SQL of the MySQL users and env/dev.env.
# The generator is the server itself, run in the workspace container. A second run keeps every secret.
set -eu
docker compose run --rm workspace cargo run -p app --bin barpraza-server -- secrets
