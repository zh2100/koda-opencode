import { expect, test } from "@playwright/test"
import { base64Encode } from "@opencode-ai/core/util/encode"
import { fixture } from "../smoke/session-timeline.fixture"
import { mockOpenCodeServer } from "../utils/mock-server"

for (const direction of ["ltr", "rtl"]) {
  test(`handles a Chinese project link in the session Markdown (${direction})`, async ({ page, context, baseURL }) => {
    const opened: string[] = []
    const popups: string[] = []
    const desktop = process.env.PROJECT_LINKS_DESKTOP_TEST === "1"
    await context.route(/^https?:\/\//, (route) =>
      new URL(route.request().url()).origin === baseURL ? route.fallback() : route.abort(),
    )
    await mockOpenCodeServer(page, {
      protocol: "v2",
      sessions: fixture.sessions.map((session) => ({ ...session, directory: "D:\\测试" })),
      directory: "D:\\测试",
      project: { ...fixture.project, worktree: "D:\\测试" },
      provider: fixture.provider,
      pageMessages: () => ({ items: [] }),
    })
    await page.route("**/__test/open-local-file", (route) => {
      opened.push(route.request().postData() ?? "")
      return route.fulfill({ status: 204 })
    })
    await page.route(`**/api/session/${fixture.sourceID}/message?*`, (route) =>
      route.fulfill({
        json: {
          data: [
            {
              id: "msg_project_link_assistant",
              seq: 2,
              type: "assistant",
              agent: "build",
              model: { providerID: "opencode", id: "claude-opus-4-6" },
              time: { created: 1700000001000, completed: 1700000002000 },
              content: [{ type: "text", text: "[打开作品](鹈鹕骑自行车3D.html)\n\n[官网](https://example.com)" }],
              finish: "stop",
            },
            { id: "msg_project_link_user", seq: 1, type: "user", time: { created: 1700000000000 }, text: "展示作品" },
          ],
          cursor: {},
        },
      }),
    )
    await page.addInitScript(() => {
      localStorage.setItem("app-version.v1", JSON.stringify({ version: "1.18.29" }))
      localStorage.setItem(
        "settings.v3",
        JSON.stringify({ general: { newLayoutDesigns: true, newInterfaceNoticeDismissed: true } }),
      )
      localStorage.setItem("opencode.global.dat:language", JSON.stringify({ locale: "zh" }))
    })
    const href = `/${base64Encode("D:\\测试")}/session/${fixture.sourceID}`
    await page.goto(href)
    const link = page.getByRole("link", { name: "打开作品", exact: true })
    await expect(link).toHaveAttribute("href", "鹈鹕骑自行车3D.html")
    await page.evaluate((dir) => {
      document.documentElement.dir = dir
    }, direction)
    page.on("popup", (popup) => popups.push(popup.url()))
    const url = page.url()
    await link.click()
    if (desktop) await expect.poll(() => opened).toEqual([new URL("file:///D:/测试/鹈鹕骑自行车3D.html").href])
    if (!desktop) await expect(page.getByText("加载文件失败", { exact: true })).toBeVisible()
    await expect(page).toHaveURL(url)
    expect(popups).toEqual([])
    await expect(page.getByRole("link", { name: "官网", exact: true })).toHaveAttribute("href", "https://example.com")
  })
}
