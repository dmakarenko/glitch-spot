#!/usr/bin/env bash
# ABOUTME: Posts a sealed snapshot to the Desktop receive route and prints the HTTP status.
# ABOUTME: Usage: scripts/post-sealed-fixture.sh <base url> <sender id> <sealed file>
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 <base url> <sender id> <sealed file>" >&2
  exit 2
fi

curl --silent --show-error --output /dev/null --write-out '%{http_code}\n' \
  --request POST \
  --header "X-Glitch-Spot-Sender: $2" \
  --header 'Content-Type: application/octet-stream' \
  --data-binary "@$3" \
  "${1%/}/receive"
