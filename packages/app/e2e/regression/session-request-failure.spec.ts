import { expect, test } from "@playwright/test"
import { base64Encode } from "@opencode-ai/core/util/encode"
import { fixture } from "../smoke/session-timeline.fixture"
import { mockOpenCodeServer } from "../utils/mock-server"
import { installSseTransport } from "../utils/sse-transport"

for (const [message, expected] of [
  ["Provider endpoint or resource not found (HTTP 404)", "未找到提供商接口或请求的资源（HTTP 404）"],
  ["Provider reported an error in the response stream", "提供商在响应流中报告了错误"],
  ["Provider request failed", "Provider request failed"],
]) {
  test(`localizes a hydrated provider failure without rewriting older errors: ${message}`, async ({
    page,
    baseURL,
  }) => {
    await page.route(/^https?:\/\//, (route) =>
      new URL(route.request().url()).origin === baseURL ? route.fallback() : route.abort(),
    )
    await mockOpenCodeServer(page, {
      protocol: "v2",
      sessions: fixture.sessions,
      directory: fixture.directory,
      project: fixture.project,
      provider: fixture.provider,
      pageMessages: () => ({ items: [] }),
    })
    await page.route(`**/api/session/${fixture.sourceID}/message?*`, (route) =>
      route.fulfill({
        json: {
          data: [
            {
              id: "msg_assistant",
              seq: 2,
              type: "assistant",
              agent: "build",
              model: { providerID: "relay", id: "grok-4.7" },
              time: { created: 1700000001000, completed: 1700000002000 },
              content: [],
              finish: "error",
              error: { type: "unknown", message },
            },
            { id: "msg_user", seq: 1, type: "user", time: { created: 1700000000000 }, text: "First" },
          ],
          cursor: {},
        },
      }),
    )
    await page.addInitScript(() =>
      localStorage.setItem("opencode.global.dat:language", JSON.stringify({ locale: "zh" })),
    )
    await page.goto(`/${base64Encode(fixture.directory)}/session/${fixture.sourceID}`)
    await expect(page.locator('[data-timeline-row="Error"]')).toHaveText(expected)
  })
}

for (const [locale, direction] of [
  ["en", "ltr"],
  ["en", "rtl"],
  ["ar", "rtl"],
  ["zh", "ltr"],
]) {
  test(`request failure is terminal during busy status and survives hydration (${locale}, ${direction})`, async ({
    page,
    baseURL,
  }) => {
    await page.route(/^https?:\/\//, (route) =>
      new URL(route.request().url()).origin === new URL(baseURL ?? "http://127.0.0.1:48174").origin
        ? route.fallback()
        : route.abort(),
    )
    const transport = await installSseTransport<object>(page, { server: baseURL ?? "http://127.0.0.1:48174" })
    const user = {
      id: "msg_failure_question",
      seq: 1,
      type: "user",
      time: { created: 1700000000000 },
      text: "First question — سؤال 12",
    }
    const failure = {
      id: "msg_failure_terminal",
      seq: 2,
      type: "request-failed",
      time: { created: 1700000001000 },
      userMessageID: user.id,
      category: "startup-timeout",
    }
    await mockOpenCodeServer(page, {
      protocol: "v2",
      sessions: fixture.sessions,
      directory: fixture.directory,
      project: fixture.project,
      provider: fixture.provider,
      pageMessages: () => ({ items: [] }),
      sessionStatus: { [fixture.sourceID]: { type: "busy" } },
    })
    await page.route(`**/api/session/${fixture.sourceID}/message?*`, (route) =>
      route.fulfill({ json: { data: [user], cursor: {} } }),
    )
    await page.addInitScript((locale) => {
      localStorage.setItem("app-version.v1", JSON.stringify({ version: "1.18.29" }))
      localStorage.setItem(
        "settings.v3",
        JSON.stringify({ general: { newLayoutDesigns: true, newInterfaceNoticeDismissed: true } }),
      )
      localStorage.setItem("opencode.global.dat:language", JSON.stringify({ locale }))
    }, locale)
    await page.goto(`/${base64Encode(fixture.directory)}/session/${fixture.sourceID}`)
    await transport.waitForConnection()
    await expect(page.getByText(user.text, { exact: true })).toBeVisible()
    await page.evaluate((direction) => {
      document.documentElement.dir = direction
    }, direction)
    const event = {
      id: "evt_failure_terminal",
      type: "session.next.request.failed",
      created: failure.time.created,
      location: { directory: fixture.directory },
      durable: { aggregateID: fixture.sourceID, seq: failure.seq, version: 1 },
      data: {
        sessionID: fixture.sourceID,
        timestamp: failure.time.created,
        messageID: failure.id,
        userMessageID: user.id,
        category: failure.category,
      },
    }
    await transport.send(event)
    await transport.send(event)
    const error = page.locator('[data-timeline-row="Error"]')
    const text =
      locale === "zh"
        ? "会话初始化超时。未发送提供商请求。"
        : "Session initialization timed out. No provider request was sent."
    await expect(error).toHaveCount(1)
    await expect(error).toContainText(text)
    await expect(page.locator('[data-timeline-row="Thinking"], [data-timeline-row="Retry"]')).toHaveCount(0)
    await expect(page.locator("html")).toHaveAttribute("lang", new RegExp(`^${locale}`))
    await expect(page.locator("html")).toHaveAttribute("dir", direction)

    // Refresh hydrates only the durable messages, without replaying the SSE fixture.
    await page.route(`**/api/session/${fixture.sourceID}/message?*`, (route) =>
      route.fulfill({ json: { data: [failure, user], cursor: {} } }),
    )
    await page.reload()
    await page.evaluate((direction) => {
      document.documentElement.dir = direction
    }, direction)
    await expect(error).toHaveCount(1)
    await expect(error).toContainText(text)
    await expect(page.locator('[data-timeline-row="Thinking"], [data-timeline-row="Retry"]')).toHaveCount(0)
    await expect(page.getByText(user.text, { exact: true })).toHaveCount(1)
  })
}
