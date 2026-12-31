#!/bin/sh
# Starts the MySQL of the tests and waits until it answers. A second call changes nothing.
set -eu
docker compose -f compose.test.yaml up -d --wait
