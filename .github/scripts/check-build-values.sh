#!/usr/bin/env bash
# Fails when a value of the build (docs/your-own-build.md) is missing from the
# environment: an app of ours would show no links, no contacts, and send no
# statistics. The workflows run it for our repository only, before building:
# a fork builds with what it has.
#
#     check-build-values.sh
set -euo pipefail

for name in \
    ANALYTICS_UPLOAD_URL \
    SCOUT4ALL_PRIVACY_URL \
    SCOUT4ALL_SUPPORT_EMAIL \
    SCOUT4ALL_REPORTS_EMAIL \
    SCOUT4ALL_DATA_CONTROLLER \
    SCOUT4ALL_WEBSITE; do
    [ -n "${!name:-}" ] || { echo "no ${name}: set it in the variables of the repository"; exit 1; }
done
