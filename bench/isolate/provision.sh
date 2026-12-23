#!/usr/bin/env bash
# Docker, the dev container tool, and nothing that wakes up during a measurement.
set -euo pipefail
{
    systemctl list-units --type=timer --all --plain --no-legend | awk '{ print $1 }'
    echo cron.service unattended-upgrades.service
} | xargs systemctl mask --now --quiet
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -qq --yes --no-install-recommends apparmor ca-certificates curl docker.io git xz-utils >/dev/null
usermod --append --groups docker vagrant
devcontainer_version=0.93.0
curl -fsSL "https://raw.githubusercontent.com/devcontainers/cli/v$devcontainer_version/scripts/install.sh" |
    sh -s -- --version "$devcontainer_version" --prefix /opt/devcontainers >/dev/null
ln -sf /opt/devcontainers/bin/devcontainer /usr/local/bin/devcontainer
