// Run with Spotlight v0.4.0, Docker Buildx and read access to the public registries.
export default {
  terminal: {
    title: "NeoC2   /   Pin a multi-platform release",
    command: ["/bin/bash", "--norc", "-i"],
    env: { PS1: "$ ", HISTFILE: "/dev/null" },
  },
  async run({ terminal, capture }) {
    for (const registry of ["flyingdice", "ghcr.io/flying-dice"]) {
      for (const program of ["neoc", "neocloud"]) {
        const ref = registry + "/" + program + ":0.0.3"
        await capture.caption("Check the " + program + " release digest and both Linux platforms")
        await terminal.run("clear")
        await terminal.run("docker buildx imagetools inspect " + ref + " | grep -E '^(Digest:|  Platform:)'")
        await terminal.waitFor(/linux\/arm64/, 30000)
        await capture.wait(3500)
      }
    }
  },
}
