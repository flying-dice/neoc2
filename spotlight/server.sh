#!/usr/bin/env bash
# Run inside server.Dockerfile with a private network namespace and a new database.
set -euo pipefail
case "${1:-}" in
  20|35|36|37|38|39) ;;
  *) echo 'Choose ticket 20, 35, 36, 37, 38 or 39' >&2; exit 1 ;;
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
if [[ $TICKET == 20 || $TICKET == 38 || $TICKET == 39 ]]; then
  export NEOCLOUD_API_TOKEN="$token"
fi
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

if [[ $TICKET == 38 ]]; then
  spotlight /src/spotlight/console.ts /out/neoc2-38.webm
  exit
elif [[ $TICKET == 20 ]]; then
  neocloud init shop
  sed -i 's/Hello from NeoCloud/Morning menu/' shop/main.luau
elif [[ $TICKET == 39 ]]; then
  install /tools/operator /usr/local/bin/operator
  export NEOCLOUD_BIN=/usr/local/bin/neocloud
  neocloud init shop
  for name in Breakfast Lunch; do
    sed "s/Hello from NeoCloud/$name/" shop/main.luau > menu
    cp -r shop release
    mv menu release/main.luau
    tar czf "$name.tar.gz" -C release .
    mv release "$name"
  done
  api apps/shop/deployments --fail --data-binary @Breakfast.tar.gz >/dev/null
elif [[ $TICKET == 36 ]]; then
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
elif [[ $TICKET == 37 ]]; then
  mkdir release
  echo '{"apis":["@neocloud/http"]}' > release/neocloud.json
  for tag in v1 v2 v3; do
    if [[ $tag == v3 ]]; then
      echo '{"apis":["@neocloud/http","@neocloud/kv"]}' > release/neocloud.json
    fi
    printf 'require("@neocloud/http").on_request(function() return "%s" end)\n' "$tag" > release/main.luau
    tar czf "$tag.tgz" -C release .
  done
  echo '{"repository":"example/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}' > source.json
  api apps/shop/source --fail --json @source.json >/dev/null
  api 'apps/shop/sync?repository=example/shop&asset=shop.tar.gz&tag=v1' --fail --data-binary @v1.tgz >/dev/null
  jq -n --arg sha "$(sha256sum v1.tgz | cut -d' ' -f1)" \
    '{repository:"example/shop",asset:"shop.tar.gz",tag:"v1",sha256:$sha,grant:["@neocloud/http"]}' > approval.json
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
