#!/usr/bin/env bash
# Disposable Linux x86-64 container only. The two data directories live here.
set -euo pipefail
umask 077
: "${CANDIDATE:?Set CANDIDATE to the verified version, including v}"
work=$(mktemp -d)
cd "$work"
export HOME=$work PATH="$work/bin:/usr/lib/postgresql/16/bin:$PATH"
export NEOC_INSTALL_DIR="$work/bin"
NEOCLOUD_API_TOKEN=$(cat /proc/sys/kernel/random/uuid)
export NEOCLOUD_API_TOKEN
printf 'Authorization: Bearer %s\n' "$NEOCLOUD_API_TOKEN" > header
export NEOCLOUD_URL=http://127.0.0.1:8080
password=$(cat /proc/sys/kernel/random/uuid)
export NEOCLOUD_DATABASE_URL="postgres://operator:$password@127.0.0.1:5432/neocloud"
pg_ctlcluster 16 main start
runuser -u postgres -- psql -X -v ON_ERROR_STOP=1 <<SQL
CREATE ROLE operator LOGIN CREATEDB CREATEROLE PASSWORD '$password';
CREATE DATABASE neocloud OWNER operator;
SQL
unset password
mkdir shop
echo '{"apis":["@neocloud/http","@neocloud/kv","@neocloud/sql"]}' > shop/neocloud.json
cat > shop/main.luau <<'LUA'
local kv = require("@neocloud/kv")
local sql = require("@neocloud/sql")
require("@neocloud/http").on_request(function(request)
    if request.method == "POST" then
        kv.put("menu", "breakfast")
        sql.batch({{sql="CREATE TABLE orders (id int); INSERT INTO orders VALUES (42)"}})
    end
    local row = sql.query("SELECT id FROM orders"):get(1)
    return kv.get("menu") .. " order " .. tostring(row:get("id"))
end)
LUA
tar czf shop.tgz -C shop .
sha256sum shop/* > project.sha256
cat > demo <<'SH'
#!/usr/bin/env bash
set -euo pipefail
install_release() {
  NEOC_VERSION="$1" NEOC_RELEASE_DIR="$2" bash /src/scripts/install.sh neoc neocloud
}
start_server() {
  neocloud serve --listen 127.0.0.1:8080 >server.log 2>&1 &
  echo $! > server.pid
  for attempt in {1..150}; do
    if curl -fs -H @header "$NEOCLOUD_URL/api/apps" >/dev/null; then return; fi
    sleep .1
  done
  exit 1
}
stop_server() {
  kill "$(cat server.pid)"
  for attempt in {1..100}; do
    if ! curl -s -H @header "$NEOCLOUD_URL/api/apps" >/dev/null; then return; fi
    sleep .1
  done
  exit 1
}
check_order() {
  answer=$(curl -fsS "$@" "$NEOCLOUD_URL/apps/shop/")
  test "$answer" = "breakfast order 42"
  echo "$answer"
}
case "$1" in
  install)
    install_release v0.0.2 /old
    start_server
    curl -fsS -H @header --data-binary @shop.tgz "$NEOCLOUD_URL/api/apps/shop/deployments" >/dev/null
    check_order -X POST ;;
  backup)
    stop_server
    runuser -u postgres -- pg_dumpall > cluster.sql
    sha256sum cluster.sql > backup.sha256
    sha256sum -c backup.sha256 ;;
  upgrade)
    install_release "$CANDIDATE" /candidate
    sha256sum -c project.sha256
    start_server
    check_order ;;
  recover)
    stop_server
    pg_ctlcluster 16 main stop
    sha256sum -c backup.sha256
    data=$(runuser -u postgres -- mktemp -d)
    runuser -u postgres -- initdb -D "$data" -U postgres --auth-local=trust --auth-host=scram-sha-256 >/dev/null
    runuser -u postgres -- pg_ctl -D "$data" -o "-k $data" -l "$data/log" -w start
    # initdb already created the original cluster's bootstrap superuser.
    LC_ALL=C awk '!done && $0 == "CREATE ROLE postgres;" { done = 1; next } { print }' cluster.sql |
      runuser -u postgres -- psql -h "$data" -U postgres -d postgres -X -v ON_ERROR_STOP=1 >/dev/null
    install_release v0.0.2 /old
    start_server
    check_order ;;
  *) exit 2 ;;
esac
SH
chmod 700 demo
if [[ ${1:-} == test ]]; then
  for step in install backup upgrade recover; do ./demo "$step"; done
else
  install /tools/spotlight-linux-x64 /usr/local/bin/spotlight
  spotlight /src/spotlight/upgrade.ts /out/neoc2-41.webm
fi
