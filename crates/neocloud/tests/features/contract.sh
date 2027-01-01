set -eu
work=$(mktemp -d)
work=$(cd "$work" && pwd) # in case that TMPDIR is relative
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
cd "$work"
printf 'Authorization: Bearer %s\n' "$NEOCLOUD_TOKEN" > token-header
api() {
  curl --silent --fail-with-body --write-out '\n' --header @token-header "$@"
}

# Takes the status that a refusal has to have, and then what `api` takes.
refused() {
  expected=$1
  shift
  code=0
  status=$(api --output refusal.json --write-out '%{http_code}' "$@") || code=$?
  # Curl ends with 22 for a refusal, and with others if the network fails.
  if [ "$code $status" != "22 $expected" ]; then
    echo "expected $expected, and got $status (curl ended with $code)" >&2
    exit 1
  fi
  cat refusal.json
  echo
}

app="$NEOCLOUD_URL/api/apps/contract-example"
refused 404 "$app/deployments" > /dev/null # or there is such an app already
mkdir hello
echo 'require("@lute/net/server").serve(function() return "one" end)' > hello/main.luau
tar -czf hello.tar.gz -C hello .
api --data-binary @hello.tar.gz "$app/deployments"

echo 'require("@lute/net/server").serve(function() return "two" end)' > hello/main.luau
tar -czf hello.tar.gz -C hello .
api --data-binary @hello.tar.gz "$app/deployments"
api "$NEOCLOUD_URL/api/apps"
api "$app/deployments"
api --json '{"version": 1}' "$app/rollback"
curl --silent --fail-with-body --write-out '\n' "$NEOCLOUD_URL/apps/contract-example/"
echo 'error("no")' > hello/main.luau
tar -czf hello.tar.gz -C hello .
refused 422 --data-binary @hello.tar.gz "$app/deployments"
refused 404 --json '{"version": 7}' "$app/rollback"
if answer=$(api "$NEOCLOUD_URL/api/cluster"); then
  echo "$answer"
else
  case "$answer" in
    *'"code":"unsupported"'*) echo "this server shows no cluster" ;;
    *)
      echo "it failed: $answer" >&2
      exit 1
      ;;
  esac
fi
capabilities=$(api "$NEOCLOUD_URL/api/capabilities")
if printf '%s\n' "$capabilities" | grep -F '"GET /api/apps/{app}/logs"' > /dev/null; then
  echo "this server has logs"
fi
api "$NEOCLOUD_URL/api/health"
api "$app"
api "$app/logs?limit=2"
api "$app/deployments/2"
if printf '%s\n' "$capabilities" | grep -F '"GET /api/apps/{app}/deployments/{version}/code"' > /dev/null; then
  api "$app/deployments/2/code"
fi
api --json '{"version": 2, "method": "GET", "path": "/"}' "$app/invoke"
api --request DELETE "$app"
refused 404 "$app/deployments"
echo "it is gone"
