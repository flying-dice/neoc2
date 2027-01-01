// Use the console embedded in the local server. The demo container has only loopback.
export default {
  url: process.env.NEOCLOUD_URL + "/console/",
  async run({ page, capture }) {
    const at = (id: string) => page.getByTestId(id)
    const click = (id: string) => at(id).click()
    const show = async (id: string, text?: string) => {
      const target = text ? at(id).filter({ hasText: text }) : at(id)
      await target.waitFor({ state: "visible", timeout: 15000 })
      await capture.wait(2200)
    }
    const deploy = async (menu: string, version: number) => {
      const code = 'local http = require("@neocloud/http")\nhttp.on_request(function()\n    return "' + menu + '"\nend)'
      await at("app-code").fill(code)
      await capture.wait(2200)
      await click("deploy-submit")
      await show("project-version", "Version " + version)
    }
    await capture.caption("Connect to the console served by NeoCloud")
    await at("connect-token").fill(process.env.NEOCLOUD_API_TOKEN!)
    await capture.wait(1300)
    await click("connect-submit")
    await show("create-project")
    await capture.caption("Create a café menu using only the HTTP binding")
    await click("create-project")
    await at("app-name").fill("cafe")
    await deploy("Breakfast", 1)
    await capture.caption("Inspect the files in version 1")
    await click("tab-code")
    await show("code-files")
    await click("code-view")
    await show("code-source", "Breakfast")
    await capture.caption("Publish a new menu from the editor")
    await click("deploy-project")
    await deploy("Lunch", 2)
    await capture.caption("Check the deployment events")
    await click("tab-logs")
    await show("logs-list")
    await capture.caption("Choose the breakfast release from the history")
    await click("tab-deployments")
    await show("rollback-1")
    await click("rollback-1")
    await show("confirm-rollback")
    await click("confirm-rollback")
    await show("project-version", "Version 1")
    await capture.caption("Send a request and verify the restored menu")
    await click("tab-invoke")
    await click("invoke-submit")
    await show("invoke-result", "Breakfast")
  },
}
