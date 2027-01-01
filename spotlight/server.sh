#!/usr/bin/env bash
# Run inside server.Dockerfile with a private network namespace and a new database.
set -euo pipefail
case "${1:-}" in
  35|36) ;;
  *) echo 'Choose ticket 35 or 36' >&2; exit 1 ;;
esac
export TICKET=$1
umask 077
work=$(mktemp -d)
cd "$work"
export HOME="$work"
install /tools/neocloud /usr/local/bin/neocloud
install /tools/spotlight-linux-x64 /usr/local/bin/spotlight
pg_ctlcluster 16 main start
password=$(cat /proc/sys/kernel/random/uuid)
runuser -u postgres -- psql -X -v ON_ERROR_STOP=1 <<SQL
CREATE ROLE operator LOGIN CREATEDB CREATEROLE PASSWORD '$password';
CREATE DATABASE neocloud OWNER operator;
SQL
token=$(cat /proc/sys/kernel/random/uuid)
printf 'Authorization: Bearer %s\n' "$token" > request.header
export NEOCLOUD_URL=http://127.0.0.1:8080
NEOCLOUD_DATABASE_URL="postgres://operator:$password@127.0.0.1/neocloud" \
NEOCLOUD_SECRET_KEY="$(openssl rand -hex 32)" \
NEOCLOUD_API_TOKEN="$token" \
  neocloud serve --listen 127.0.0.1:8080 >server.log 2>&1 &
server=$!
trap 'kill "$server" 2>/dev/null || true' EXIT
unset token password
cat > /usr/local/bin/api <<'SH'
#!/bin/sh
path=$1
shift
curl -sS -H @request.header -w '\n' "$@" "$NEOCLOUD_URL/api/$path"
SH
chmod 700 /usr/local/bin/api
for attempt in {1..100}; do
  if api apps --fail >/dev/null 2>&1; then break; fi
  kill -0 "$server" || { cat server.log >&2; exit 1; }
  sleep 0.1
done
api apps --fail | jq -e '.apps == []' >/dev/null

if [[ $TICKET == 36 ]]; then
  mkdir settings
  echo '{"apis":["@neocloud/http","@neocloud/env"],"vars":{"MODE":"standard"}}' > settings/neocloud.json
  cat > settings/main.luau <<'LUA'
  local env = require("@neocloud/env")
  require("@neocloud/http").on_request(function()
      local state = env.get("KEY") and "configured" or "unset"
      return env.get("MODE") .. " / key " .. state
  end)
LUA
  tar czf settings.tgz -C settings .
  for app in shop kiosk; do
    api "apps/$app/deployments" --fail --data-binary @settings.tgz >/dev/null
  done
  for change in setup rotate; do
    jq -Rn '{secrets:{KEY:input}}' < /proc/sys/kernel/random/uuid > "$change.json"
  done
  jq '.settings.MODE = "express"' setup.json > open.json
else
  neocloud init shop
  tar czf good.tgz -C shop .
  sed 's/Hello from NeoCloud/Shop ready/' shop/main.luau > fixed.luau
  echo 'error("startup failed")' > shop/main.luau
  tar czf broken.tgz -C shop .
  mv fixed.luau shop/main.luau
  tar czf fixed.tgz -C shop .
fi
spotlight /src/spotlight/admin.ts "/out/neoc2-$TICKET.webm"
