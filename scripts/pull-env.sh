#!/bin/sh
# Writes `.env` from the variables of the GitHub repository (`gh`, signed in),
# for a local build with the values of the releases. The server of the
# statistics stays commented out: a build of the sources would send test data
# there. `--force` replaces an existing `.env`.
set -eu

cd "$(dirname "$0")/.."

if [ -e .env ] && [ "${1:-}" != "--force" ]; then
    echo ".env is there already: --force to replace it" >&2
    exit 1
fi

repository="$(gh repo view --json url --jq .url)"
values="$(gh variable list --json name,value \
    --jq '.[] | select(.name | startswith("SCOUT4ALL_")) | "\(.name)=\"\(.value)\""')"
server="$(gh variable list --json name,value \
    --jq '.[] | select(.name == "ANALYTICS_UPLOAD_URL") | "#\(.name)=\"\(.value)\""')"

{
    echo "# from the variables of ${repository}: scripts/pull-env.sh"
    echo "SCOUT4ALL_REPOSITORY_URL=\"${repository}\""
    echo "${values}"
    echo "# uncomment to send the statistics of this build to the server"
    echo "${server}"
} > .env

# cargo doesn't watch a file that wasn't there
touch core/build.rs
echo "written .env"
