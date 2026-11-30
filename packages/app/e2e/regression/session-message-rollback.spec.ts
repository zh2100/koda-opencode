import { expect, test } from "@playwright/test"
import { base64Encode } from "@opencode-ai/core/util/encode"
import { fixture } from "../smoke/session-timeline.fixture"
import { mockOpenCodeServer } from "../utils/mock-server"

for (const outcome of ["commit", "reload", "reject"]) {
  test(`message rollback: ${outcome}`, async ({ page, baseURL }) => {
    const sessionID = fixture.sourceID
    const path = `/api/session/${sessionID}`
    const target = {
      id: "msg_target",
      type: "user",
      seq: 1,
      time: { created: 1700000000000 },
      text: "Review this spreadsheet",
      files: [
        { mime: "application/vnd.ms-excel", name: "sample.xls", uri: "data:application/vnd.ms-excel;base64,AA==" },
      ],
    }
    const later = { id: "msg_later", type: "user", seq: 2, time: { created: 1700000001000 }, text: "Later question" }
    const requests: string[] = []
    const prompts: unknown[] = []
    let committed = false
    await page.route(/^https?:\/\//, (route) =>
      new URL(route.request().url()).origin === baseURL ? route.fallback() : route.abort(),
    )
    await mockOpenCodeServer(page, { ...fixture, protocol: "v2", pageMessages: () => ({ items: [] }) })
    await page.route(
      (url) => url.pathname === "/api/model",
      (route) =>
        route.fulfill({
          json: {
            location: {
              directory: fixture.directory,
              project: { id: fixture.project.id, directory: fixture.directory },
            },
            data: [
              {
                id: "claude-opus-4-6",
                providerID: "opencode",
                name: "Fixture model",
                api: { type: "native", id: "claude-opus-4-6", settings: {} },
                capabilities: { tools: false, input: ["text"], output: ["text"] },
                request: { headers: {}, body: {} },
                variants: [],
                time: { released: 0 },
                cost: [],
                status: "active",
                enabled: true,
                limit: { context: 4096, output: 256 },
              },
            ],
          },
        }),
    )
    await page.route(
      (url) => url.pathname === `${path}/message`,
      (route) => route.fulfill({ json: { data: committed ? [target] : [later, target], cursor: {} } }),
    )
    await page.route(
      (url) => url.pathname === `${path}/revert/stage`,
      (route) => {
        requests.push("stage")
        expect(route.request().postDataJSON()).toEqual({ messageID: target.id })
        return route.fulfill({ json: { data: { messageID: target.id } } })
      },
    )
    await page.route(
      (url) => url.pathname === `${path}/revert/commit`,
      (route) => {
        requests.push("commit")
        committed = outcome !== "reject"
        return committed
          ? route.fulfill({ status: 204 })
          : route.fulfill({ status: 500, json: { message: "commit failed" } })
      },
    )
    await page.route(
      (url) => ["agent", "model"].some((key) => url.pathname === `${path}/${key}`),
      (route) => route.fulfill({ status: 204 }),
    )
    await page.route(
      (url) => url.pathname === `${path}/prompt`,
      (route) => {
        prompts.push(route.request().postDataJSON().prompt)
        return route.fulfill({ status: 204 })
      },
    )
    await page.addInitScript(() =>
      localStorage.setItem("opencode.global.dat:language", JSON.stringify({ locale: "zh" })),
    )
    await page.goto(`/${base64Encode(fixture.directory)}/session/${sessionID}`)
    const input = page.locator('[data-component="prompt-input"]')
    await expect(page.getByText(later.text, { exact: true })).toBeVisible()
    await input.fill("Unsent draft")
    await page.getByText(target.text, { exact: true }).hover()
    const refreshed = page.waitForResponse(
      (res) => requests.includes("commit") && new URL(res.url()).pathname === `${path}/message`,
    )
    await page.getByRole("button", { name: "回滚到此消息", exact: true }).first().click()
    await refreshed
    expect(requests).toEqual(["stage", "commit"])
    expect(prompts).toEqual([])
    if (!committed) {
      await expect(input).toHaveText("Unsent draft")
      return
    }
    await expect(page.getByText(later.text, { exact: true })).toHaveCount(0)
    await expect(page.getByText(target.text, { exact: true })).toBeVisible()
    await expect(input).toHaveText("")
    if (outcome === "reload") {
      await page.reload()
      await expect(page.getByText(target.text, { exact: true })).toBeVisible()
      await expect(input).toHaveText("")
    }
    expect(prompts).toEqual([])
    await input.fill("Fresh question")
    await input.press("Enter")
    await expect.poll(() => prompts).toEqual([{ text: "Fresh question" }])
  })
}
