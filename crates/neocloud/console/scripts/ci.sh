#!/usr/bin/env bash
# All checks of the console, as CI runs them. From any folder:
#
#   bash scripts/ci.sh frontend    unit tests, types, build, stories, test ids, and whether ../console.tar.gz is what the build gives
#   bash scripts/ci.sh lifecycle   scripts/lifecycle.mjs in Chromium, against a real server with a PostgreSQL of its own
#   bash scripts/ci.sh             both
#
# It needs Linux, Bun 1.5.0 and Node 22. `lifecycle` also needs PostgreSQL, openssl, and a server that was built with the current archive:
# `cargo build -p neocloud --bin neocloud`.
#
#   NEOCLOUD_BIN           the server, target/debug/neocloud by default
#   PLAYWRIGHT_CHROMIUM    a Chromium to use in place of the one that belongs to the Playwright in bun.lock, which this downloads otherwise
#   CONSOLE_SCREENSHOTS    a folder for the pictures of lifecycle.mjs
#
# It changes only node_modules/, dist/ and storybook-static/. The server and PostgreSQL get a temporary folder and end with this.
set -euo pipefail

BUN=1.5.0

console=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
invoked_from=$PWD
work=$(mktemp -d)
postgres=

fail() {
  echo "ci: $*" >&2
  exit 1
}

# PostgreSQL refuses to run as root, and its packages bring a user for it.
as_postgres() {
  if [ "$(id -u)" = 0 ]; then
    runuser -u postgres -- "$@"
  else
    "$@"
  fi
}

clean_up() {
  status=$?
  trap - EXIT
  set +e
  # The server, or what `together` has started.
  for pid in $(jobs -p); do kill "$pid" 2> /dev/null; done
  wait 2> /dev/null
  if [ -n "$postgres" ]; then
    as_postgres "$postgres/pg_ctl" stop -D "$work/postgres/data" --mode=immediate > /dev/null 2>&1
  fi
  rm -rf "$work"
  exit "$status"
}
trap clean_up EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

install() {
  command -v bun > /dev/null || fail "this needs Bun $BUN"
  [ "$(bun --version)" = "$BUN" ] || fail "this needs Bun $BUN, and $(bun --version) is installed"
  bun install --frozen-lockfile
  if [ -z "${PLAYWRIGHT_CHROMIUM:-}" ]; then
    # Without the variable, this would also remove the browsers of other projects from the folder that all of them share.
    # Playwright 1.59 never ends unpacking it with Node 26.
    PLAYWRIGHT_SKIP_BROWSER_GC=1 timeout 300 node_modules/.bin/playwright-core install --only-shell chromium \
      || fail "Chromium cannot be installed with Node $(node --version): use Node 22, or set PLAYWRIGHT_CHROMIUM"
  fi
}

# Runs the scripts of package.json at the same time, and shows what each has said once all have ended.
together() {
  local name pids='' pid failed=0
  for name in "$@"; do
    bun run "$name" > "$work/$name.log" 2>&1 &
    pids="$pids $!"
  done
  for pid in $pids; do
    name=$1
    shift
    if wait "$pid"; then
      echo "== $name: ok"
    else
      failed=1
      echo "== $name: FAILED"
    fi
    cat "$work/$name.log"
  done
  return "$failed"
}

frontend() {
  bun test tests/deploy.test.ts
  # They write to different folders.
  together check build build-storybook
  node scripts/pack.mjs --check
  bun run check:testids
}

# Debian does not put `initdb` on the `PATH`.
find_postgres() {
  local folder
  if command -v initdb > /dev/null; then
    dirname "$(command -v initdb)"
    return
  fi
  for folder in /usr/lib/postgresql/*/bin; do
    if [ -x "$folder/initdb" ]; then
      echo "$folder"
      return
    fi
  done
  fail "this needs PostgreSQL: install the package \`postgresql\`"
}

# The logins of apps belong to a whole PostgreSQL and not to one database, so the server gets a PostgreSQL of its own. It is only on a socket.
# As the operators' guide says, the server's login can create logins and databases, and is no superuser.
start_postgres() {
  local bin password
  bin=$(find_postgres)
  password=$(openssl rand -hex 24)
  mkdir "$work/postgres"
  (umask 077 && openssl rand -hex 24 > "$work/postgres/superuser")
  # `mktemp` lets only its owner in.
  chmod 711 "$work"
  if [ "$(id -u)" = 0 ]; then chown -R postgres "$work/postgres"; fi
  as_postgres "$bin/initdb" -D "$work/postgres/data" --username=postgres --auth=scram-sha-256 --pwfile="$work/postgres/superuser" --no-sync > "$work/initdb.log" 2>&1 \
    || { cat "$work/initdb.log" >&2; fail "PostgreSQL cannot be set up"; }
  postgres=$bin
  as_postgres "$bin/pg_ctl" start -D "$work/postgres/data" --wait --log="$work/postgres/log" \
    --options="-c listen_addresses= -c fsync=off -k $work/postgres" > /dev/null \
    || { cat "$work/postgres/log" >&2; fail "PostgreSQL does not start"; }
  PGPASSWORD=$(cat "$work/postgres/superuser") "$bin/psql" --quiet --no-psqlrc --set=ON_ERROR_STOP=1 --host="$work/postgres" --username=postgres --dbname=postgres << SQL
CREATE ROLE neocloud LOGIN CREATEROLE CREATEDB PASSWORD '$password';
CREATE DATABASE neocloud OWNER neocloud;
SQL
  database="postgres://neocloud:$password@localhost/neocloud?host=$work/postgres"
}

# Port 0 takes a free one, so that this never meets a server that is there already.
start_server() {
  local tries=0 server
  token=$(openssl rand -hex 32)
  NEOCLOUD_DATABASE_URL=$database NEOCLOUD_API_TOKEN=$token NEOCLOUD_SECRET_KEY=$(openssl rand -hex 32) \
    "$binary" serve --listen 127.0.0.1:0 > "$work/server.log" 2>&1 &
  server=$!
  url=
  while [ -z "$url" ]; do
    if ! kill -0 "$server" 2> /dev/null || [ "$tries" = 300 ]; then
      cat "$work/server.log" >&2
      fail "the server does not start"
    fi
    tries=$((tries + 1))
    sleep 0.2
    url=$(sed -n 's|^NeoCloud is at \(http://.*\)/$|\1|p' "$work/server.log")
  done
}

lifecycle() {
  start_postgres
  start_server
  echo "== lifecycle: $("$binary" --version) at $url, with $("$postgres/postgres" --version)"
  if ! NEOCLOUD_URL=$url NEOCLOUD_API_TOKEN=$token node scripts/lifecycle.mjs; then
    echo "== the output of the server:" >&2
    cat "$work/server.log" >&2
    return 1
  fi
}

mode=${1:-all}
case "$mode" in
  frontend | lifecycle | all) ;;
  *) fail "usage: bash scripts/ci.sh [frontend | lifecycle]" ;;
esac

# Before anything that takes long.
if [ "$mode" != frontend ]; then
  binary=${NEOCLOUD_BIN:-${CARGO_TARGET_DIR:-$console/../../../target}/debug/neocloud}
  case "$binary" in /*) ;; *) binary=$invoked_from/$binary ;; esac
  [ -x "$binary" ] || fail "there is no server at $binary: run \`cargo build -p neocloud --bin neocloud\`, or set NEOCLOUD_BIN"
  find_postgres > /dev/null
  command -v openssl > /dev/null || fail "this needs openssl"
fi

cd "$console"
install
if [ "$mode" != lifecycle ]; then frontend; fi
if [ "$mode" != frontend ]; then lifecycle; fi
