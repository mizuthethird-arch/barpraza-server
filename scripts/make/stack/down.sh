#!/bin/sh
# make down: stops all of the stack. The data in the volumes stays.
set -eu
docker compose --profile tools down
