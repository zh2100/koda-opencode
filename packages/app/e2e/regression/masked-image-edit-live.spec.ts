import { expect, test, type APIRequestContext, type Page } from "@playwright/test"
import { writeFile } from "node:fs/promises"
import http from "node:http"
import { startChromeTrace } from "../performance/chrome-trace"

test("real Server: original bytes, historical branch, close/switch while admitted, reload and unsent attachment", async ({
  page,
  request,
  baseURL,
}) => {
  test.setTimeout(120_000)
  const state = await (await request.get("/__acceptance")).json()
  const external: string[] = []
  await page.route(/^https?:\/\//, (route) => {
    if (new URL(route.request().url()).origin === baseURL) return route.continue()
    external.push(route.request().url())
    return route.abort()
  })
  await page.addInitScript(() => {
    localStorage.setItem("app-version.v1", JSON.stringify({ version: "1.18.29" }))
    localStorage.setItem(
      "settings.v3",
      JSON.stringify({
        general: {
          newLayoutDesigns: true,
          layoutTransitionEligible: true,
          newInterfaceNoticeDismissed: true,
        },
      }),
    )
    localStorage.setItem("opencode.global.dat:language", JSON.stringify({ locale: "en" }))
  })
  const href = (id: string) => `/${Buffer.from(state.directory).toString("base64url")}/session/${id}`
  await page.goto(href(state.sessionID))
  const original = page
    .locator('[data-component="tool-image-attachments"]')
    .getByRole("button", { name: "original.png" })
  const editor = page.locator('[data-component="masked-image-editor"]')
  const cards = page.locator('[data-component="image-edit-result"]')
  const submit = async (prompt: string, wait = true) => {
    await editor.getByRole("button", { name: "Paint area to edit", exact: true }).click()
    await paint(page)
    await editor.getByRole("textbox").fill(prompt)
    await editor.getByRole("button", { name: "Review request", exact: true }).click()
    await editor.getByRole("button", { name: "Send image edit", exact: true }).click()
    if (!wait) return
    await expect(editor.getByText("Image added to the original session", { exact: true })).toBeVisible()
    await page.keyboard.press("Escape")
  }
  await expect(original).toBeEnabled()
  await original.click()
  await submit("B — العربية 12%")
  await expect(cards).toHaveCount(1)
  await page.reload()
  await expect(cards.getByRole("img")).toHaveJSProperty("naturalWidth", 128)
  await cards.getByRole("img").click()
  await submit("C from historical B")
  await expect(cards).toHaveCount(2)
  await original.click()
  await submit("D from A")
  await expect(cards).toHaveCount(3)
  await expect(cards.locator("p.whitespace-pre-wrap")).toHaveText([
    "B — العربية 12%",
    "C from historical B",
    "D from A",
  ])
  const beforeHold = await (await request.get("/__acceptance")).json()
  expect(beforeHold.received.map((item: { image: string }) => item.image)).toEqual([
    state.original,
    state.edited,
    state.original,
  ])
  expect(beforeHold.inputs).toEqual(state.inputs)

  await original.click()
  await submit("hold while switched", false)
  await expect.poll(async () => (await (await request.get("/__acceptance")).json()).received.length).toBe(4)
  await page.keyboard.press("Escape")
  await page.goto(href(state.otherID))
  await expect(cards).toHaveCount(0)
  await request.post("/__acceptance/release", { data: "hold while switched" })
  await expect
    .poll(
      async () =>
        (await (await request.get("/__acceptance")).json()).messages.filter(
          (item: { type: string }) => item.type === "image-edit-result",
        ).length,
    )
    .toBe(4)
  await expect(cards).toHaveCount(0)
  await page.goto(href(state.sessionID))
  await expect(cards).toHaveCount(4)

  // An unsent attachment remains in the composer; only its edited result is appended.
  await page.locator('[data-action="prompt-attach"]').click()
  const chooser = page.waitForEvent("filechooser")
  await page.getByRole("menuitem", { name: "Images and files" }).click()
  await (
    await chooser
  ).setFiles({ name: "unsent.png", mimeType: "image/png", buffer: Buffer.from(state.original, "base64") })
  const unsent = page.getByRole("img", { name: "unsent.png", exact: true })
  await unsent.click()
  await submit("edited unsent attachment")
  await expect(cards).toHaveCount(5)
  await expect(unsent).toBeVisible()
  await page.locator('[data-slot="prompt-attachments"]').getByRole("button", { name: "Remove attachment" }).click()
  await expect(unsent).toHaveCount(0)
  await page.reload()
  const uploadedCard = cards.filter({ hasText: "edited unsent attachment" })
  await expect(uploadedCard.getByRole("img")).toHaveJSProperty("naturalWidth", 128)
  await uploadedCard.getByRole("img").click()
  await expect(editor.getByRole("button", { name: "Paint area to edit", exact: true })).toBeEnabled()
  await page.keyboard.press("Escape")

  // Reject the network request before it reaches Server: closing cannot report admission.
  const blocked = Promise.withResolvers<void>()
  await page.route(/\/api\/image-edit\?/, (route) => {
    blocked.resolve()
    return route.abort()
  })
  await original.click()
  await submit("not admitted", false)
  await blocked.promise
  await expect(editor.getByText("Image added to the original session", { exact: true })).toHaveCount(0)
  await page.keyboard.press("Escape")
  expect((await (await request.get("/__acceptance")).json()).received).toHaveLength(5)
  await page.unroute(/\/api\/image-edit\?/)

  // Lose only the HTTP success response after a real commit; receipt recovery is read-only.
  await page.route(/\/api\/image-edit\?/, async (route) => {
    const response = await route.fetch()
    expect(response.status()).toBe(200)
    await route.abort()
  })
  await original.click()
  await submit("lost successful response", false)
  await expect.poll(async () => (await (await request.get("/__acceptance")).json()).received.length).toBe(6)
  await expect(editor.locator("button[data-primary]", { hasText: "Check the same request" })).toBeVisible()
  await page.unroute(/\/api\/image-edit\?/)
  await editor.locator("button[data-primary]", { hasText: "Check the same request" }).click()
  await expect(editor.getByText("Image added to the original session", { exact: true })).toBeVisible()
  await page.keyboard.press("Escape")
  await expect(cards).toHaveCount(6)
  expect((await (await request.get("/__acceptance")).json()).received).toHaveLength(6)

  // Check a real receipt reload failure in RTL; only that GET is interrupted.
  let failedRead = false
  await page.route(/\/api\/image-edit\/receipt\?/, (route) => {
    if (failedRead) return route.continue()
    failedRead = true
    return route.abort()
  })
  await page.reload()
  await page.locator("html").evaluate((element) => element.setAttribute("dir", "rtl"))
  await expect(cards).toHaveCount(6)
  const failed = cards.filter({ has: page.getByRole("alert") })
  await expect(failed).toHaveCount(1)
  await failed.getByRole("button", { name: "Reload saved image", exact: true }).click()
  await expect(cards.getByRole("img")).toHaveCount(6)
  await expect(cards.first().getByRole("img")).toHaveJSProperty("naturalWidth", 128)
  await page.unroute(/\/api\/image-edit\/receipt\?/)

  const final = await (await request.get("/__acceptance")).json()
  expect(final.received).toHaveLength(6)
  expect(final.inputs).toEqual(state.inputs)
  expect(final.messages.map((item: { type: string }) => item.type)).toEqual([
    "user",
    "assistant",
    ...Array(6).fill("image-edit-result"),
  ])
  expect(final.unexpected).toEqual([])
  // External font requests are blocked; none can be a model or image provider request.
  expect(external.filter((url) => /images\/edits|chat\/completions|responses/.test(url))).toEqual([])
  await page.screenshot({ path: "e2e/test-results/image-edit-live.png", fullPage: true })

  // A and B are now outside the newest page. Fetching older history is a real UI scroll.
  await request.post("/__acceptance/tail")
  const tailState = await (await request.get("/__acceptance")).json()
  const newest = page.waitForResponse((response) => {
    const url = new URL(response.url())
    return url.pathname === `/api/session/${state.sessionID}/message` && !url.searchParams.has("cursor")
  })
  await page.reload()
  const newestBody = await (await newest).json()
  expect(JSON.stringify(newestBody)).not.toContain("msg_real_original")
  await expect(page.getByText("Unrelated tail conversation 13", { exact: true })).toBeVisible()
  await expect(original).toHaveCount(0)
  const older = page.waitForResponse((response) => {
    const url = new URL(response.url())
    return url.pathname === `/api/session/${state.sessionID}/message` && url.searchParams.has("cursor")
  })
  const scroller = page.locator("[data-scrollable]").filter({ has: page.locator("[data-session-title]") })
  await scroller.hover()
  await page.mouse.wheel(0, -100000)
  expect((await older).ok()).toBe(true)
  await expect(original).toBeEnabled()
  const historicalB = cards.filter({ hasText: "B — العربية 12%" })
  await historicalB.getByRole("img").click()
  await submit("B after browser pagination")
  await expect.poll(async () => (await (await request.get("/__acceptance")).json()).received.length).toBe(7)

  // The browser goes offline only after Server/provider admission, then catches up from durable history.
  await page.getByRole("button", { name: "Jump to latest", exact: true }).click()
  const paged = cards.filter({ hasText: "B after browser pagination" })
  await expect(paged.getByRole("img")).toHaveJSProperty("naturalWidth", 128)
  await paged.getByRole("img").click()
  await submit("hold browser offline", false)
  await expect.poll(async () => (await (await request.get("/__acceptance")).json()).received.length).toBe(8)
  await page.context().setOffline(true)
  await page.keyboard.press("Escape")
  await request.post("/__acceptance/release", { data: "hold browser offline" })
  await expect
    .poll(
      async () =>
        (await (await request.get("/__acceptance")).json()).messages.filter(
          (item: { type: string }) => item.type === "image-edit-result",
        ).length,
    )
    .toBe(8)
  await page.context().setOffline(false)
  const recovered = cards.filter({ hasText: "hold browser offline" })
  await expect(recovered).toHaveCount(1)
  await expect(recovered.getByRole("img")).toHaveJSProperty("naturalWidth", 128)
  await page.reload()
  await expect(recovered).toHaveCount(1)
  await expect(recovered.getByRole("img")).toHaveJSProperty("naturalWidth", 128)
  const replayed = await (await request.get("/__acceptance")).json()
  expect(replayed.received).toHaveLength(8)
  expect(replayed.received.slice(6).map((item: { image: string }) => item.image)).toEqual([state.edited, state.edited])
  expect(replayed.inputs).toEqual(tailState.inputs)
  expect(replayed.unexpected).toEqual([])
  await expect(unsent).toHaveCount(0)
  await scroller.hover()
  await page.mouse.wheel(0, -100000)
  await expect(uploadedCard.getByRole("img")).toHaveJSProperty("naturalWidth", 128)
  await uploadedCard.getByRole("img").click()
  await submit("reedit after clearing the unsent attachment")
  const cleared = await (await request.get("/__acceptance")).json()
  expect(cleared.received).toHaveLength(9)
  expect(cleared.received[8].image).toBe(state.edited)
  expect(cleared.messages.filter((item: { type: string }) => item.type === "image-edit-result")).toHaveLength(9)
  expect(cleared.inputs).toEqual(tailState.inputs)
})

test("real Server: multiple large PNG receipts, scroll, download and blob cleanup", async ({
  page,
  browser,
  request,
  baseURL,
}, testInfo) => {
  const cycles = Number(process.env.IMAGE_ACCEPTANCE_SOAK_CYCLES ?? 0)
  if (!Number.isSafeInteger(cycles) || cycles < 0 || cycles > 100) throw new Error("Invalid soak cycles")
  test.setTimeout(cycles ? 600_000 : 120_000)
  const state = await (await request.get("/__acceptance")).json()
  await page.route(/^https?:\/\//, (route) =>
    new URL(route.request().url()).origin === baseURL ? route.continue() : route.abort(),
  )
  await page.addInitScript(() => {
    localStorage.setItem("app-version.v1", JSON.stringify({ version: "1.18.29" }))
    localStorage.setItem(
      "settings.v3",
      JSON.stringify({
        general: { newLayoutDesigns: true, layoutTransitionEligible: true, newInterfaceNoticeDismissed: true },
      }),
    )
    localStorage.setItem("opencode.global.dat:language", JSON.stringify({ locale: "en" }))
    const create = URL.createObjectURL.bind(URL)
    const revoke = URL.revokeObjectURL.bind(URL)
    URL.createObjectURL = (blob) => {
      const url = create(blob)
      performance.mark(`acceptance:blob:create:${url}`)
      return url
    }
    URL.revokeObjectURL = (url) => {
      performance.mark(`acceptance:blob:revoke:${url}`)
      revoke(url)
    }
  })
  const href = (id: string) => `/${Buffer.from(state.directory).toString("base64url")}/session/${id}`
  await page.goto(href(state.otherID))
  await expect(page.locator('[data-action="prompt-attach"]')).toBeEnabled()
  const large = await page.evaluate(() => {
    const canvas = document.createElement("canvas")
    canvas.width = 2048
    canvas.height = 2048
    const context = canvas.getContext("2d")
    if (!context) throw new Error("Canvas unavailable")
    const image = context.createImageData(2048, 2048)
    let seed = 123456789
    for (let index = 0; index < image.data.length; index += 4) {
      seed ^= seed << 13
      seed ^= seed >>> 17
      seed ^= seed << 5
      image.data[index] = seed & 255
      image.data[index + 1] = (seed >>> 8) & 255
      image.data[index + 2] = (seed >>> 16) & 255
      image.data[index + 3] = 255
    }
    // Limit entropy so Base64 stays inside the public 8 MiB limit.
    image.data.fill(255, 2048 * 680 * 4)
    context.putImageData(image, 0, 0)
    return canvas.toDataURL("image/png").split(",")[1]
  })
  expect(large.length).toBeLessThan(8 * 1024 * 1024)
  expect(Buffer.from(large, "base64").length).toBeGreaterThan(3 * 1024 * 1024)
  await request.post("/__acceptance/large", { data: large })
  const cdp = await page.context().newCDPSession(page)
  await cdp.send("Performance.enable")
  await cdp.send("HeapProfiler.collectGarbage")
  const before = await cdp.send("Runtime.getHeapUsage")
  const start = performance.now()
  await page.locator('[data-action="prompt-attach"]').click()
  const chooser = page.waitForEvent("filechooser")
  await page.getByRole("menuitem", { name: "Images and files" }).click()
  await (await chooser).setFiles({ name: "large.png", mimeType: "image/png", buffer: Buffer.from(large, "base64") })
  const editor = page.locator('[data-component="masked-image-editor"]')
  const cards = page.locator('[data-component="image-edit-result"]')
  const samples: number[] = []
  for (const index of [0, 1, 2, 3]) {
    if (index === 0) await page.getByRole("img", { name: "large.png", exact: true }).click()
    if (index > 0) await cards.getByRole("img", { name: `large receipt ${index - 1}`, exact: true }).click()
    await editor.getByRole("button", { name: "Paint area to edit", exact: true }).click()
    await paint(page)
    await editor.getByRole("textbox").fill(`large receipt ${index}`)
    await editor.getByRole("button", { name: "Review request", exact: true }).click()
    const submitted = performance.now()
    await editor.getByRole("button", { name: "Send image edit", exact: true }).click()
    await expect(editor.getByText("Image added to the original session", { exact: true })).toBeVisible()
    await page.keyboard.press("Escape")
    await expect(cards.getByRole("img", { name: `large receipt ${index}`, exact: true })).toHaveJSProperty(
      "naturalWidth",
      2048,
    )
    samples.push(performance.now() - submitted)
  }
  await page.locator('[data-slot="prompt-attachments"]').getByRole("button", { name: "Remove attachment" }).click()
  const reload =
    process.env.IMAGE_ACCEPTANCE_PERFORMANCE === "1"
      ? await (async () => {
          const stopTrace = await startChromeTrace(page, "large-image-receipts-reload")
          try {
            const start = performance.now()
            await page.reload()
            await expect(cards).toHaveCount(4)
            for (const index of [0, 1, 2, 3]) {
              await expect(cards.getByRole("img", { name: `large receipt ${index}`, exact: true })).toHaveJSProperty(
                "naturalWidth",
                2048,
              )
            }
            const decodedMs = performance.now() - start
            const receipts = await page.evaluate(() =>
              performance
                .getEntriesByType("resource")
                .filter((entry) => entry.name.includes("/api/image-edit/receipt?"))
                .map((entry) => entry.toJSON()),
            )
            expect(receipts).toHaveLength(4)
            return { decodedMs, receipts }
          } finally {
            await stopTrace?.()
          }
        })()
      : undefined
  await cdp.send("HeapProfiler.collectGarbage")
  const loaded = await cdp.send("Runtime.getHeapUsage")
  const downloaded = page.waitForEvent("download")
  await cards.filter({ hasText: "large receipt 3" }).getByRole("link", { name: "Download image" }).click()
  const stream = await (await downloaded).createReadStream()
  const chunks: Buffer[] = []
  for await (const chunk of stream) chunks.push(Buffer.from(chunk))
  expect(Buffer.concat(chunks).toString("base64")).toBe(large)
  const scroller = page.locator("[data-scrollable]").filter({ has: page.locator("[data-session-title]") })
  const scrollStart = performance.now()
  await scroller.hover()
  await page.mouse.wheel(0, -100000)
  await expect(cards.getByRole("img", { name: "large receipt 0", exact: true })).toBeInViewport()
  await page.mouse.wheel(0, 100000)
  await expect(cards.getByRole("img", { name: "large receipt 3", exact: true })).toBeInViewport()
  const scrollMs = performance.now() - scrollStart
  const activeBlobs = {
    origin: await page.evaluate(() => performance.timeOrigin),
    urls: await cards
      .getByRole("link", { name: "Download image" })
      .evaluateAll((elements) =>
        elements.map((element) => element.getAttribute("href")).filter((url): url is string => !!url),
      ),
  }
  expect(activeBlobs.urls).toHaveLength(4)
  await page.getByRole("button", { name: /Original acceptance session image-acceptance-project/ }).click()
  await expect(cards.getByRole("img", { name: "large receipt 3", exact: true })).toHaveCount(0)
  expect(await page.evaluate(() => performance.timeOrigin)).toBe(activeBlobs.origin)
  await expect
    .poll(() =>
      page.evaluate((urls) => {
        const entries = performance.getEntriesByType("mark")
        const revoked = new Set(
          entries
            .filter((item) => item.name.startsWith("acceptance:blob:revoke:"))
            .map((item) => item.name.replace("acceptance:blob:revoke:", "")),
        )
        return urls.filter((url) => !revoked.has(url)).length
      }, activeBlobs.urls),
    )
    .toBe(0)
  await cdp.send("HeapProfiler.collectGarbage")
  const after = await cdp.send("Runtime.getHeapUsage")
  if (cycles && process.env.IMAGE_ACCEPTANCE_MEMORY_CONTROL) {
    const { runReceiptMemoryControl } = await import("../performance/image-edit/receipt-memory-control")
    await runReceiptMemoryControl(page, browser, request, testInfo, cycles, { ...state, imageData: large })
  }
  if (cycles && !process.env.IMAGE_ACCEPTANCE_MEMORY_CONTROL) {
    const { runReceiptSoak } = await import("../performance/image-edit/receipt-soak")
    await runReceiptSoak(page, browser, request, testInfo, cycles, state.directory)
  }
  const final = await (await request.get("/__acceptance")).json()
  expect(final.received.slice(state.received.length)).toHaveLength(4)
  expect(final.received.slice(state.received.length).map((item: { image: string }) => item.image)).toEqual(
    Array(4).fill(large),
  )
  expect(final.inputs).toEqual(state.inputs)
  expect(final.unexpected).toEqual([])
  await writeFile(
    testInfo.outputPath("large-receipts-performance.json"),
    JSON.stringify(
      {
        width: 2048,
        height: 2048,
        pngBytes: Buffer.from(large, "base64").length,
        cards: 4,
        submitToDecodedMs: samples,
        reload,
        scrollRoundTripMs: scrollMs,
        totalMs: performance.now() - start,
        heap: { before, loaded, after },
      },
      null,
      2,
    ),
  )
})

test("deleting the original session closes its open result editor without resubmitting", async ({
  page,
  request,
  baseURL,
}) => {
  const id = "ses_delete_open_result"
  const { state, params, editor } = await openUploadEditor(page, request, baseURL, id)
  await editor.getByRole("textbox").fill("delete with result open")
  await editor.getByRole("button", { name: "Review request", exact: true }).click()
  await editor.getByRole("button", { name: "Send image edit", exact: true }).click()
  await expect(editor.getByText("Image added to the original session", { exact: true })).toBeVisible()
  await page.keyboard.press("Escape")
  const card = page.locator('[data-component="image-edit-result"]').filter({ hasText: "delete with result open" })
  const url = await card.getByRole("link", { name: "Download image", exact: true }).getAttribute("href")
  if (!url?.startsWith("blob:")) throw new Error("Expected a card-owned Blob URL")
  await card.getByRole("img").click()
  await expect(editor.getByRole("button", { name: "Paint area to edit", exact: true })).toBeEnabled()
  expect((await request.delete(`/api/session/${id}`, { params })).ok()).toBe(true)
  await expect(card).toHaveCount(0)
  await expect(editor).toHaveCount(0)
  expect(
    await page.evaluate(
      (url) =>
        fetch(url).then(
          (r) => r.ok,
          () => false,
        ),
      url,
    ),
  ).toBe(false)
  expect((await (await request.get("/__acceptance")).json()).received).toHaveLength(state.received.length + 1)
})

test("deleting a session after provider admission does not deliver or redirect the late result", async ({
  page,
  request,
  baseURL,
}) => {
  const id = "ses_delete_admitted_edit"
  const prompt = "hold until original session deleted"
  const { state, params, editor } = await openUploadEditor(page, request, baseURL, id)
  const otherHistory = async () => {
    const response = await request.get(`/api/session/${state.otherID}/message`, { params })
    expect(response.ok()).toBe(true)
    return response.json()
  }
  const before = await otherHistory()
  // Keep a real HTTP waiter alive even when the dialog aborts its own request on deletion.
  const response = Promise.withResolvers<{ status: number; body: string; id: string }>()
  await page.route(/\/api\/image-edit\?/, async (route) => {
    if (new URL(route.request().url()).origin !== baseURL) return route.abort()
    try {
      const result = await route.fetch({ maxRetries: 0, maxRedirects: 0 })
      response.resolve({ status: result.status(), body: await result.text(), id: route.request().postDataJSON().id })
      await route.fulfill({ response: result })
    } catch (error) {
      response.reject(error)
      throw error
    }
  })
  await editor.getByRole("textbox").fill(prompt)
  await editor.getByRole("button", { name: "Review request", exact: true }).click()
  await editor.getByRole("button", { name: "Send image edit", exact: true }).click()
  try {
    await expect
      .poll(async () => (await (await request.get("/__acceptance")).json()).received.at(-1)?.prompt)
      .toBe(prompt)
    expect((await request.delete(`/api/session/${id}`, { params })).ok()).toBe(true)
    await expect(editor).toHaveCount(0)
  } finally {
    expect((await request.post("/__acceptance/release", { data: prompt })).ok()).toBe(true)
  }
  const late = await response.promise
  expect(late.status).toBe(400)
  expect(JSON.parse(late.body)).toMatchObject({ kind: "image-edit-scope" })
  expect(late.body).not.toContain(state.edited)
  expect(await otherHistory()).toEqual(before)
  expect(
    (
      await request.get("/api/image-edit/receipt", {
        params: { ...params, id: late.id, scopeType: "session", scopeID: id },
      })
    ).status(),
  ).toBe(400)
  const after = await (await request.get("/__acceptance")).json()
  expect(after.inputs).toEqual(state.inputs)
  expect(after.received.slice(state.received.length)).toMatchObject([{ prompt, image: state.original }])
  expect(after.unexpected).toEqual([])
  await expect(page.getByText("Image added to the original session", { exact: true })).toHaveCount(0)
})

test("recovering from a missed deletion closes the result editor without a reload", async ({
  page,
  request,
  baseURL,
}, testInfo) => {
  if (!baseURL || new URL(baseURL).hostname !== "127.0.0.1") throw new Error("Expected loopback fixture")
  // Disconnect even already-open SSE sockets. The independent API client can still delete the session.
  let offline = false
  let streams = 0
  const reads: { path: string; status: number }[] = []
  const proxy = http.createServer((req, res) => {
    if (offline) return res.destroy()
    const upstream = http.request(baseURL, { path: req.url, method: req.method, headers: req.headers }, (response) => {
      if (response.headers["content-type"]?.includes("text/event-stream")) streams++
      const path = req.url?.split("?")[0]
      if (path && req.method === "GET" && path.startsWith("/api/session/"))
        reads.push({ path, status: response.statusCode ?? 502 })
      res.writeHead(response.statusCode ?? 502, response.headers)
      response.on("error", () => res.destroy())
      response.pipe(res)
    })
    res.on("close", () => upstream.destroy())
    upstream.on("error", () => res.destroy())
    req.pipe(upstream)
  })
  await new Promise<void>((resolve) => proxy.listen(0, "127.0.0.1", resolve))
  try {
    const address = proxy.address()
    if (!address || typeof address === "string") throw new Error("Expected loopback listener")
    const id = "ses_missed_delete_result"
    const prompt = "delete while disconnected"
    const { state, params, editor } = await openUploadEditor(page, request, `http://127.0.0.1:${address.port}`, id)
    const receipt = page.waitForRequest((req) => new URL(req.url()).pathname === "/api/image-edit/receipt")
    await editor.getByRole("textbox").fill(prompt)
    await editor.getByRole("button", { name: "Review request", exact: true }).click()
    await editor.getByRole("button", { name: "Send image edit", exact: true }).click()
    await expect(editor.getByText("Image added to the original session", { exact: true })).toBeVisible()
    await page.keyboard.press("Escape")
    const card = page.locator('[data-component="image-edit-result"]').filter({ hasText: prompt })
    const url = await card.getByRole("link", { name: "Download image", exact: true }).getAttribute("href")
    if (!url?.startsWith("blob:")) throw new Error("Expected card-owned Blob URL")
    const query = Object.fromEntries(new URL((await receipt).url()).searchParams)
    expect(query.scopeID).toBe(id)
    const otherHistory = async () => {
      const result = await request.get(`/api/session/${state.otherID}/message`, { params })
      expect(result.ok()).toBe(true)
      return result.json()
    }
    const other = await otherHistory()
    await card.getByRole("img").click()
    await expect(editor.getByRole("button", { name: "Paint area to edit", exact: true })).toBeEnabled()
    await expect.poll(() => streams).toBeGreaterThan(0)
    // A transport failure alone is not a deletion. Reconnect once with the session intact.
    const initial = streams
    const intact = reads.length
    offline = true
    proxy.closeAllConnections()
    await expect(editor).toBeVisible()
    offline = false
    await expect.poll(() => streams).toBeGreaterThan(initial)
    await expect.poll(() => reads.slice(intact)).toContainEqual({ path: `/api/session/${id}`, status: 200 })
    await expect(editor.getByRole("button", { name: "Paint area to edit", exact: true })).toBeEnabled()
    const before = streams
    const origin = await page.evaluate(() => performance.timeOrigin)
    const offset = reads.length
    offline = true
    proxy.closeAllConnections()
    expect((await request.delete(`/api/session/${id}`, { params })).ok()).toBe(true)
    const missing = await request.get(`/api/session/${id}`, { params })
    expect(missing.status()).toBe(404)
    expect(await missing.json()).toMatchObject({ _tag: "SessionNotFoundError", sessionID: id })
    const denied = await request.get("/api/image-edit/receipt", { params: query })
    expect(denied.status()).toBe(400)
    expect(await denied.json()).toMatchObject({ kind: "image-edit-scope" })
    await expect(editor).toBeVisible()
    offline = false
    await expect.poll(() => streams).toBeGreaterThan(before)
    try {
      await expect(editor).toHaveCount(0)
      await expect(card).toHaveCount(0)
      expect(reads.slice(offset)).toContainEqual({ path: `/api/session/${id}`, status: 404 })
    } finally {
      const after = await (await request.get("/__acceptance")).json()
      const observed = {
        streams: [before, streams],
        sessionStatus: missing.status(),
        receiptStatus: denied.status(),
        recoveryReads: reads.slice(offset),
        sameDocument: (await page.evaluate(() => performance.timeOrigin)) === origin,
        editorCount: await editor.count(),
        cardCount: await card.count(),
        blobBytes: await page.evaluate(
          (url) =>
            fetch(url).then(
              async (r) => (await r.blob()).size,
              () => null,
            ),
          url,
        ),
        providerPrompts: after.received.slice(state.received.length).map((item: { prompt: string }) => item.prompt),
        otherUnchanged: JSON.stringify(await otherHistory()) === JSON.stringify(other),
      }
      await writeFile(testInfo.outputPath("recovery-observation.json"), JSON.stringify(observed, null, 2))
      expect
        .soft(observed)
        .toMatchObject({ sameDocument: true, blobBytes: null, providerPrompts: [prompt], otherUnchanged: true })
      expect.soft(after.inputs).toEqual(state.inputs)
      expect.soft(after.unexpected).toEqual([])
    }
  } finally {
    const closed = new Promise<void>((resolve) => proxy.close(() => resolve()))
    proxy.closeAllConnections()
    await closed
  }
})

test("lost success response survives a page reload and reconciles the original edit read-only", async ({
  page,
  request,
  baseURL,
}, testInfo) => {
  const id = "ses_reload_lost_edit"
  const prompt = "reload before checking the lost response"
  const { state, params, editor } = await openUploadEditor(page, request, baseURL, id)
  const history = async (sessionID: string) => {
    const response = await request.get(`/api/session/${sessionID}/message`, { params })
    expect(response.ok()).toBe(true)
    return response.json()
  }
  const before = await history(state.otherID)
  expect((await history(id)).data).toEqual([])
  const posts: string[] = []
  await page.route(/\/api\/image-edit\?/, async (route) => {
    if (new URL(route.request().url()).origin !== baseURL) return route.abort()
    expect(route.request().method()).toBe("POST")
    posts.push(route.request().postDataJSON().id)
    const response = await route.fetch({ maxRetries: 0, maxRedirects: 0 })
    expect(response.status()).toBe(200)
    await route.abort("connectionreset")
  })
  await editor.getByRole("textbox").fill(prompt)
  await editor.getByRole("button", { name: "Review request", exact: true }).click()
  await editor.getByRole("button", { name: "Send image edit", exact: true }).click()
  await expect(editor.getByRole("alert")).toBeVisible()
  expect(posts).toHaveLength(1)
  const editID = posts[0]
  const committed = await history(id)
  expect(committed.data).toMatchObject([{ type: "image-edit-result", sessionID: id, editID, prompt }])
  await page.reload()
  const card = page.locator('[data-component="image-edit-result"]')
  await expect(card).toHaveCount(1)
  await expect(card.getByRole("img")).toHaveJSProperty("naturalWidth", 128)
  await card.getByRole("img").click()
  const check = editor.getByRole("button", { name: "Check the same request", exact: true })
  const recovered = page.waitForResponse((response) => {
    const url = new URL(response.url())
    return (
      url.origin === baseURL &&
      url.pathname === "/api/image-edit/receipt" &&
      url.searchParams.get("id") === editID &&
      url.searchParams.get("scopeID") === id &&
      response.request().method() === "GET"
    )
  })
  await check.click()
  const receipt = await recovered
  expect(receipt.status()).toBe(200)
  expect(await receipt.json()).toMatchObject({
    id: editID,
    state: "published",
    result: { messageID: committed.data[0].id },
  })
  await expect(editor.getByText("Image added to the original session", { exact: true })).toBeVisible()
  await expect(check).toHaveCount(0)
  await page.keyboard.press("Escape")
  await expect(card).toHaveCount(1)
  expect(await history(id)).toEqual(committed)
  expect(await history(state.otherID)).toEqual(before)
  const after = await (await request.get("/__acceptance")).json()
  expect(posts).toEqual([editID])
  expect(after.received.slice(state.received.length)).toMatchObject([{ prompt }])
  expect(after.inputs).toEqual(state.inputs)
  expect(after.unexpected).toEqual([])
  await writeFile(
    testInfo.outputPath("reload-recovery.json"),
    JSON.stringify({
      sessionID: id,
      editID,
      messageID: committed.data[0].id,
      submitCount: posts.length,
      providerCount: after.received.length - state.received.length,
      receiptStatus: receipt.status(),
      messages: committed.data.length,
      otherUnchanged: true,
      inputsUnchanged: true,
    }, null, 2),
  )
})

async function openUploadEditor(page: Page, request: APIRequestContext, baseURL: string | undefined, id: string) {
  const state = await (await request.get("/__acceptance")).json()
  const params = { "location[directory]": state.directory }
  expect(
    (await request.post("/api/session", { params, data: { id, location: { directory: state.directory } } })).ok(),
  ).toBe(true)
  await page.route(/^https?:\/\//, (route) =>
    new URL(route.request().url()).origin === baseURL ? route.continue() : route.abort(),
  )
  await page.addInitScript(() => {
    localStorage.setItem("app-version.v1", JSON.stringify({ version: "1.18.29" }))
    localStorage.setItem(
      "settings.v3",
      JSON.stringify({
        general: { newLayoutDesigns: true, layoutTransitionEligible: true, newInterfaceNoticeDismissed: true },
      }),
    )
    localStorage.setItem("opencode.global.dat:language", JSON.stringify({ locale: "en" }))
  })
  await page.goto(new URL(`/${Buffer.from(state.directory).toString("base64url")}/session/${id}`, baseURL).href)
  await page.locator('[data-action="prompt-attach"]').click()
  const chooser = page.waitForEvent("filechooser")
  await page.getByRole("menuitem", { name: "Images and files" }).click()
  await (
    await chooser
  ).setFiles({ name: "before-delete.png", mimeType: "image/png", buffer: Buffer.from(state.original, "base64") })
  await page.getByRole("img", { name: "before-delete.png", exact: true }).click()
  const editor = page.locator('[data-component="masked-image-editor"]')
  await editor.getByRole("button", { name: "Paint area to edit", exact: true }).click()
  await paint(page)
  return { state, params, editor }
}

async function paint(page: Page) {
  const box = await page.locator('[data-component="masked-image-editor"] canvas').boundingBox()
  if (!box) throw new Error("Mask canvas not visible")
  await page.mouse.move(box.x + box.width * 0.1875, box.y + box.height * 0.375)
  await page.mouse.down()
  await page.mouse.move(box.x + box.width * 0.25, box.y + box.height * 0.375)
  await page.mouse.up()
}
