// Each command runs against the local server prepared by server.sh.
const stories: Record<string, { title: string; steps: [string, string, RegExp][] }> = {
  "20": {
    title: "Restore a previous version from the terminal",
    steps: [
      ["Check the selected server", "neocloud list | jq -c .apps", /^\[\]$/m],
      ["Deploy a local folder", "neocloud deploy shop shop | jq '{name,version}'", /"version": 1/],
      ["Open the morning menu", "echo Live: $(curl -fsS $NEOCLOUD_URL/apps/shop/)", /^Live: Morning menu/m],
      ["Change the menu and deploy again", "sed -i 's/Morning/Lunch/' shop/main.luau; neocloud deploy shop shop | jq .version", /^2$/m],
      ["Check the live response", "echo Live: $(curl -fsS $NEOCLOUD_URL/apps/shop/)", /^Live: Lunch menu/m],
      ["Find both deployments", "neocloud history shop | jq -c '[.deployments[].version]'", /^\[2,1\]$/m],
      ["Bring breakfast back", "neocloud rollback shop 1 | jq .version", /^1$/m],
      ["Verify what visitors see", "echo Restored: $(curl -fsS $NEOCLOUD_URL/apps/shop/)", /^Restored: Morning menu/m],
      ["Check the app state through the API", "api apps/shop | jq '{state,version}'", /"version": 1/],
      ["Remove the demo app and confirm the server is empty", "neocloud remove shop --yes && neocloud list | jq -c .apps", /^\[\]$/m],
    ],
  },
  "39": {
    title: "Delegate one release through MCP",
    steps: [
      ["Discover the tools with an MCP client", "operator tools | jq -c .", /rollback_app/],
      ["Check the current version", "operator get_app shop | jq '{state,version}'", /"version": 1/],
      ["Ask for the recent events", "operator read_logs shop 5 | jq -c '[.logs[].event]'", /^\[".+"/m],
      ["Deploy the chosen archive through MCP", "operator deploy_app shop Lunch.tar.gz | jq .version", /^2$/m],
      ["Verify the public response", "echo Live: $(curl -fsS $NEOCLOUD_URL/apps/shop/)", /^Live: Lunch/m],
      ["Inspect the retained versions", "operator list_revisions shop | jq -c '[.deployments[].version]'", /^\[2,1\]$/m],
      ["Restore the requested version", "operator rollback_app shop 1 | jq .version", /^1$/m],
      ["Check the version directly with the server", "api apps/shop | jq '{name,version}'", /"version": 1/],
      ["Verify breakfast is back", "echo Restored: $(curl -fsS $NEOCLOUD_URL/apps/shop/)", /^Restored: Breakfast/m],
    ],
  },
  "35": {
    title: "Diagnose a failed deployment",
    steps: [
      ["Check the operator API", "api health | jq -c '{status,database}'", /"status":"ok"/],
      ["Deploy a working app", "api apps/shop/deployments --data-binary @good.tgz", /"version":1/],
      ["Try a release with a startup error", "api apps/shop/deployments --data-binary @broken.tgz", /"error"/],
      ["Find the failure in the app’s recent events", "api apps/shop/logs | jq -c '.logs[] | {event,location}'", /deployment_failed/],
      ["Confirm which version still serves traffic", "api apps/shop | jq '{state,version}'", /"version": 1/],
      ["Deploy the repaired handler", "api apps/shop/deployments --data-binary @fixed.tgz", /"version":2/],
      ["Verify the response through the operator API", "api apps/shop/invoke --json '{}' | jq '{status,body}'", /Shop ready/],
    ],
  },
  "36": {
    title: "Rotate one app’s settings",
    steps: [
      ["Review the capabilities granted to shop", "api apps/shop/access | jq .granted", /@neocloud\/env/],
      ["Apply a mode and a private key from a file", "api apps/shop/access --json @open.json | jq .settings", /"KEY":/],
      ["Check the shop’s response", "curl -sS $NEOCLOUD_URL/apps/shop/; echo", /^express \/ key configured$/m],
      ["The second app keeps its own defaults", "curl -sS $NEOCLOUD_URL/apps/kiosk/; echo", /^standard \/ key unset$/m],
      ["Rotate the key and check whether a restart is pending", "api apps/shop/access --json @rotate.json | jq '{pending}'", /"pending": false/],
      ["Withdraw access and inspect the unmet requirement", `api apps/shop/access --json '{"withdraw":["@neocloud/env"]}' | jq -c .unmet`, /^\["@neocloud\/env"\]$/m],
      ["Restore access for this app", `api apps/shop/access --json '{"grant":["@neocloud/env"]}' | jq -c .unmet`, /^\[\]$/m],
      ["Confirm the same shop is serving again", "echo Shop: $(curl -sS $NEOCLOUD_URL/apps/shop/)", /^Shop: express \/ key configured$/m],
    ],
  },
  "37": {
    title: "Preview a release and control promotion",
    steps: [
      ["Inspect the source and requested access", "api apps/shop/source | jq '.repository,.candidate.requested_grants'", /@neocloud\/http/],
      ["Preview the candidate before going live", `api apps/shop/preview --json '{"path":"/"}' | jq '{status,body}'`, /"body": "v1"/],
      ["Check the source, tag, digest and grant", "cat approval.json", /"sha256":/],
      ["Approve the first release", "api apps/shop/promote --json @approval.json | jq .live", /^"v1"$/m],
      ["Choose the delivery endpoint for CI", `sync='apps/shop/sync?repository=example/shop&asset=shop.tar.gz&tag='; echo "$sync"`, /^apps\/shop\/sync\?repository=example\/shop/m],
      ["Automatic updates take v2 live", 'api "${sync}v2" --data-binary @v2.tgz | jq .live', /^"v2"$/m],
      ["The next update asks for storage", 'api "${sync}v3" --data-binary @v3.tgz | jq .candidate.new_grants', /@neocloud\/kv/],
      ["The operator can review it while v2 serves traffic", "api apps/shop/source | jq '.live,.candidate.held_for'", /more_grants/],
      ["Roll back to version 1", `api apps/shop/rollback --json '{"version":1}' | jq .version`, /^1$/m],
      ["Future updates wait for the operator to resume", "api apps/shop/source | jq '{live,paused}'", /"paused": true/],
    ],
  },
}

const story = stories[process.env.TICKET!]
if (!story) throw new Error("Choose a ticket with TICKET")
export default {
  terminal: {
    title: "NeoCloud   /   " + story.title,
    command: ["/bin/sh", "-i"],
    env: { PS1: "$ ", ENV: "" },
  },
  async run({ terminal, capture }) {
    for (const [caption, command, expected] of story.steps) {
      await capture.caption(caption)
      await terminal.run(command)
      await terminal.waitFor(expected, 10000)
      await capture.wait(1600)
    }
    await capture.wait(1500)
  },
}
