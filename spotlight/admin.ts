// Each command runs against the local server prepared by server.sh.
const stories: Record<string, { title: string; steps: [string, string, RegExp][] }> = {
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
