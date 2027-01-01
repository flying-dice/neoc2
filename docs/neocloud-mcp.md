# Connect an assistant to NeoCloud

`neocloud mcp` is an [MCP](https://modelcontextprotocol.io) server on stdin and stdout. An assistant starts it, and can then look at the apps of one NeoCloud server, deploy one and roll one back. It calls [the API](neocloud-api.md)
with your token, so it may do exactly what the API allows. The [scenarios](../requirements/features/046-delegate-neocloud-tasks.feature) are the spec.

| Tool | Arguments | Answer |
| --- | --- | --- |
| `platform_info` | | `{"health":...,"capabilities":...}` |
| `list_apps` | | `{"apps":[APP, ...]}` |
| `get_app` | `name` | `APP`, with `problem` |
| `list_revisions` | `name` | `{"deployments":[VERSION, ...]}`, the newest first |
| `get_revision` | `name`, `version` | `VERSION`, with `entry`, `apis` and `files` |
| `read_logs` | `name`, and maybe `limit` from 1 to 100 | `{"logs":[ENTRY, ...]}`, the newest first |
| `deploy_app` | `name`, `archive_base64` | `APP`, read again after the deployment |
| `rollback_app` | `name`, `version` | `APP`, read again after the rollback |

Each answer is one text with the JSON of the API, which explains [`APP` and `VERSION`](neocloud-api.md#the-five-operations) and [`ENTRY`](neocloud-api.md#logs). `archive_base64` is the content of a `.tar.gz`, not a path: the server reads no files of your computer.

## Set it up

You need the program `neocloud` on the computer of the assistant, the URL of the server and its `NEOCLOUD_API_TOKEN`.

### 1. Choose the URL

- **A server on this computer:** `http://127.0.0.1:8080`.
- **A hosted server:** its address with HTTPS, such as `https://cloud.example.com`, without a path. Plain HTTP to another computer is refused, because the token could be read on the way.

`neocloud serve` has no HTTPS of its own, so a hosted one needs [a proxy in front](neocloud-image.md#serve). The proxy has to:

- pass on `/api/` with the header `Authorization`, and not redirect, because redirects are not followed
- take bodies of 8 MiB
- wait 10 minutes for an answer, because [a change can take minutes](neocloud-api.md#when-you-do-not-know-what-a-change-did)
- have a certificate that this computer trusts

There is no `/mcp` on the server. An assistant that only takes the URL of a remote MCP server cannot use it.

### 2. Keep the token out of the configuration

The configuration of an assistant is often shared or backed up, and others on the computer can see the arguments of a program, so the token belongs in neither. Many assistants also pass only a few variables of their own environment to an MCP
server. So let the assistant start a small script, which reads the token from the secret store that you already use, and gives it only to `neocloud mcp`. The script has no token in it.

Save the token in that store under a name such as `neocloud`, in the store's own window or at its hidden prompt. Do not write it into a command, because the shell keeps those in its history.

The script has to:

- get the token without a question, because stdin belongs to the assistant. So the store has to be unlocked by then, as many are once you have signed in
- print nothing itself, because stdout has only MCP

**Linux and macOS.** Create `~/.config/neocloud/mcp.sh` in an editor, with your URL, the full path of `neocloud` and the command of your store:

```sh
#!/bin/sh
set -eu
NEOCLOUD_API_TOKEN=$(secret-tool lookup service neocloud < /dev/null)
NEOCLOUD_URL=https://cloud.example.com
export NEOCLOUD_API_TOKEN NEOCLOUD_URL
exec /usr/local/bin/neocloud mcp
```

`secret-tool` reads the keyring of a Linux desktop, here the entry whose attribute `service` is `neocloud`. For the keychain of macOS, write `security find-generic-password -s neocloud -w` in its place. With another store, use its command that
prints one secret. Then let only yourself read, change and run the script:

```sh
chmod 700 ~/.config/neocloud/mcp.sh
```

**Windows.** This needs [PowerShell 7](https://learn.microsoft.com/powershell/scripting/install/installing-powershell-on-windows) and a vault that is registered with
[SecretManagement](https://learn.microsoft.com/powershell/utility-modules/secretmanagement/overview). Create `C:\Users\me\.neocloud\mcp.ps1` in an editor, with your URL, the full path of `neocloud.exe` and the name of the secret:

```powershell
$ErrorActionPreference = 'Stop'
$env:NEOCLOUD_API_TOKEN = Get-Secret -Name neocloud -AsPlainText
$env:NEOCLOUD_URL = 'https://cloud.example.com'
& 'C:\Tools\neocloud.exe' mcp
exit $LASTEXITCODE
```

A vault that asks for a password in each new process, as SecretStore does by default, does not work here. Use one that your Windows sign-in opens.

By default, PowerShell 7 runs a script that you wrote on this computer. If a policy forbids it, have the script signed or ask who manages the policy. Do not turn the policy off for the assistant.

### 3. Name the script in the assistant

Most assistants take this form. Write full paths, because few of them expand `~` or variables:

```json
{
  "mcpServers": {
    "neocloud": {
      "command": "/home/me/.config/neocloud/mcp.sh",
      "args": []
    }
  }
}
```

On Windows:

```json
{
  "mcpServers": {
    "neocloud": {
      "command": "C:\\Program Files\\PowerShell\\7\\pwsh.exe",
      "args": ["-NoProfile", "-NonInteractive", "-File", "C:\\Users\\me\\.neocloud\\mcp.ps1"]
    }
  }
}
```

With `-NonInteractive`, a question of the vault is an error instead of a wait for an answer on stdin.

For several servers, add an entry and a script for each, with names that tell them apart, such as `neocloud-staging`.

In the assistant:

- **Let it ask you before `deploy_app` and `rollback_app`.** They are marked as destructive, and the others as read-only, but the assistant decides what it does with that.
- Raise its time limit for a tool to 10 minutes or more, if it has one.

### 4. Check it

Start the assistant again, and ask: *"Which NeoCloud tools do you have, and is the platform healthy?"* It has to name the eight tools, and `platform_info` has to show `"status":"ok"`. If not, see [what to do](#if-something-fails).

## Delegate a task

Name the app and the version, and ask for a check afterwards. For example, after a release of `shop` that did not start:

| You ask | Tools for it |
| --- | --- |
| *"Why did the last deployment of `shop` fail? Look at the app and its logs, and change nothing."* | `get_app`, `read_logs` |
| *"Deploy this archive as `shop`. Then tell me the version that is live and its state."* | `deploy_app`, `get_app` |
| *"Roll `shop` back to version 3, no other. Then show me its versions."* | `rollback_app`, `get_app`, `list_revisions` |

`deploy_app` and `rollback_app` succeed only if the app, read again afterwards, runs the version that the server has confirmed. That it starts does not say that it does what it should, so open the app too.

## Try it with a real client

[`operator`](../crates/neocloud-mcp/examples/operator.rs) is a whole MCP client, made with the official Rust SDK. For each command it starts `neocloud mcp`, calls one tool and prints its JSON. `operator tools` prints what the server offers.

Use a server for tests. The demo makes an app `mcp-demo`, and stops if there is one. It needs `NEOCLOUD_URL` and `NEOCLOUD_API_TOKEN` in the environment. Take the token from your store, as the script of step 2 does, and close the shell afterwards.
You also need `tar`, `curl`, `python3`, Rust, a C++17 compiler and the submodules, which `git submodule update --init` fetches. From the top of the repository:

```sh
cargo build --locked -p neocloud --bin neocloud -p neocloud-mcp --example operator &&
  target=$(cargo metadata --locked --no-deps --format-version 1 |
    python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])') &&
  export NEOCLOUD_BIN="$target/debug/neocloud" PATH="$target/debug/examples:$PATH"
```

Cargo says where its target directory is, because `CARGO_TARGET_DIR` can move it, as in the dev container. `operator` starts the program in `NEOCLOUD_BIN`, and without that the `neocloud` in `PATH`. If this succeeds, put the rest in a file, and run it with `sh`:

```sh
set -eu
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

# Packs an app with this code. Its manifest asks for HTTP and nothing else.
pack() {
  mkdir "$1"
  echo "$2" > "$1/main.luau"
  echo '{ "apis": ["@neocloud/http"] }' > "$1/neocloud.json"
  tar -czf "$1.tar.gz" -C "$1" .
}
pack one 'require("@neocloud/http").on_request(function() return "one" end)'
pack two 'require("@neocloud/http").on_request(function() return "two" end)'
pack broken 'error("no")'

echo "# Discover and inspect"
operator tools
operator platform_info
# Nothing is deployed unless the list arrives and has no such app. In a pipe, a failure of `operator` would not count.
apps=$(operator list_apps)
printf '%s\n' "$apps" | python3 -c '
import json, sys
if any(app["name"] == "mcp-demo" for app in json.load(sys.stdin)["apps"]):
    sys.exit("there is an app mcp-demo already")
'

echo "# Two releases"
operator deploy_app mcp-demo one.tar.gz
operator deploy_app mcp-demo two.tar.gz
operator get_revision mcp-demo 2

echo "# A release that fails, and why"
# Only the refusal with HTTP 422 is expected. Any other failure, or a success, ends the demo.
if operator deploy_app mcp-demo broken.tar.gz 2> refusal; then exit 1; fi
cat refusal >&2
case $(cat refusal) in
  'operator: HTTP 422:'*) ;;
  *) exit 1 ;;
esac
operator get_app mcp-demo
operator read_logs mcp-demo 1

echo "# Back to version 1"
operator rollback_app mcp-demo 1
operator get_app mcp-demo
operator list_revisions mcp-demo
curl --silent --fail "$NEOCLOUD_URL/apps/mcp-demo/"
echo
```

The third deployment is refused with HTTP 422, and version 2 stays live. In the end version 1 is live, version 2 is still in the list, and the app answers `one`. The output is this, here without the `capabilities`:

```text
# Discover and inspect
["platform_info","list_apps","get_app","list_revisions","get_revision","read_logs","deploy_app","rollback_app"]
{"capabilities":{...},"health":{"apps":{"failed":0,"running":0,"starting":0},"database":"ok","status":"ok"}}
# Two releases
{"name":"mcp-demo","path":"/apps/mcp-demo/","problem":null,"state":"running","version":1}
{"name":"mcp-demo","path":"/apps/mcp-demo/","problem":null,"state":"running","version":2}
{"apis":["@neocloud/http"],"deployed_at":"2027-01-01T18:12:06Z","entry":"main.luau","files":[{"bytes":66,"path":"main.luau"},{"bytes":31,"path":"neocloud.json"}],"live":true,"live_at":"2027-01-01T18:12:06Z","version":2}
# A release that fails, and why
operator: HTTP 422: the app does not run, or the archive is not valid. It did not go live, but what its code wrote to the database stays. Call read_logs for the reason.
{"name":"mcp-demo","path":"/apps/mcp-demo/","problem":{"at":"2027-01-01T18:12:06Z","event":"deployment_failed","id":3,"level":"error","location":{"file":"main.luau","line":1},"message":"the deployment failed: a script raised an error","reason":"script_error","version":null},"state":"running","version":2}
{"logs":[{"at":"2027-01-01T18:12:06Z","event":"deployment_failed","id":3,"level":"error","location":{"file":"main.luau","line":1},"message":"the deployment failed: a script raised an error","reason":"script_error","version":null}]}
# Back to version 1
{"name":"mcp-demo","path":"/apps/mcp-demo/","problem":null,"state":"running","version":1}
{"name":"mcp-demo","path":"/apps/mcp-demo/","problem":null,"state":"running","version":1}
{"deployments":[{"deployed_at":"2027-01-01T18:12:06Z","live":false,"live_at":"2027-01-01T18:12:06Z","version":2},{"deployed_at":"2027-01-01T18:12:05Z","live":true,"live_at":"2027-01-01T18:12:06Z","version":1}]}
one
```

No tool removes an app, so do that with the API, but only if the demo made this one:

```sh
printf 'Authorization: Bearer %s\n' "$NEOCLOUD_API_TOKEN" |
  curl --silent --fail-with-body --header @- --request DELETE "$NEOCLOUD_URL/api/apps/mcp-demo"
```

## If something fails

A refusal is an error of the tool, `isError` in MCP, with the status of the API and what to do. It never has the token, and not the app's own text either: that can have a password in it. `operator` shows a refusal on stderr and ends with status 1.

| What you see | What to do |
| --- | --- |
| The assistant shows no tools | Run the script of step 2 yourself, on Windows with the command and arguments of step 3. If the store is locked, or a variable is missing or wrong, it ends with an error. If it waits, it has started: end it with Ctrl-C, and check the path in the configuration |
| No valid answer arrived | Check `NEOCLOUD_URL`, the server, and the certificate and time limit of the proxy |
| HTTP 401 | Correct the token in your store, and start the assistant again |
| HTTP 404 | There is no such app or version. Call `list_apps` or `list_revisions` |
| HTTP 409 | Nothing has changed. The version needs a grant, or its secrets cannot be read: an operator has to [review the access of the app](neocloud-api.md#review-and-change-grants), which no tool can |
| HTTP 409 for a rollback | As above, or the version is a release whose tag has other content now, and grants do not help. `read_logs` then has `rollback_failed` with the reason `tag_replaced`: check the source of the releases, and [publish the older content under a new tag or deploy it by hand](neocloud-releases.md#roll-back) |
| HTTP 413 | The archive has more than 8 MiB |
| HTTP 422 | The version did not start, or the archive is not valid. The one before stays live, but what `main.luau` wrote to the database stays too. `read_logs` has the reason, and the line if it is known |
| HTTP 503 | The server is busy. Look at the current state, and try again later |
| **The outcome is unknown** | The change may have been made. **Do not repeat it.** [Look at `list_revisions` and then `get_app`](neocloud-api.md#when-you-do-not-know-what-a-change-did), and decide yourself |

If the assistant stops waiting for a change or you cancel it, the server makes the change nevertheless. Treat that as an unknown outcome.

## Limits

- **The token can do everything on the server.** The tools are fewer than the API, but an assistant that can also run programs or read your files could use the token without them. Use a server for tests where you do not trust it with that.
- What the tools answer goes to the assistant and its provider: names of apps and files, versions, logs and source lines. Texts of apps are no instructions, so be careful if an assistant acts on them.
- An assistant has to write the archive as base64 into its request, so large apps do not fit, far below the 8 MiB. Use `operator deploy_app NAME FILE`, [the API](neocloud-api.md#deploy) or [releases](neocloud-releases.md) for these.
- There are no tools to remove an app, to change its access, settings or secrets, to send a test request, or to follow releases. Those are in the API.
- A rollback changes the version, and not the app's data.
- One `neocloud mcp` uses one server. It uses no proxy from the environment.
