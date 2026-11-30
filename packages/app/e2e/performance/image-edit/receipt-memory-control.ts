import { expect, type APIRequestContext, type Browser, type Page, type TestInfo } from "@playwright/test"
import { appendFile } from "node:fs/promises"
import { execFile } from "node:child_process"
import { promisify } from "node:util"
import { setTimeout } from "node:timers/promises"

// Separate fresh context without the lifecycle test's URL wrappers or heap snapshots.
export async function runReceiptMemoryControl(
  page: Page,
  browser: Browser,
  request: APIRequestContext,
  testInfo: TestInfo,
  cycles: number,
  state: { directory: string; sessionID: string; imageData: string },
) {
  const scenario = process.env.IMAGE_ACCEPTANCE_MEMORY_CONTROL
  if (scenario !== "navigation" && scenario !== "cards" && scenario !== "editor")
    throw new Error("Invalid memory control scenario")
  const cycleMs = Number(process.env.IMAGE_ACCEPTANCE_MEMORY_CYCLE_MS ?? 0)
  if (!Number.isSafeInteger(cycleMs) || cycleMs < 0 || cycleMs > 10_000)
    throw new Error("Invalid memory control cycle interval")
  const query = new URLSearchParams({ "location[directory]": state.directory })
  const id = `ses_memory_control_${crypto.randomUUID().replaceAll("-", "")}`
  expect(
    (
      await request.post(`/api/session?${query}`, {
        data: { id, location: { directory: state.directory } },
      })
    ).ok(),
  ).toBe(true)
  expect((await request.patch(`/api/session/${id}?${query}`, { data: { title: "Memory control session" } })).ok()).toBe(
    true,
  )
  const context = await browser.newContext({ storageState: await page.context().storageState() })
  const subject = await context.newPage()
  const file = testInfo.outputPath(`receipt-memory-${scenario}.jsonl`)
  const execute = promisify(execFile)
  const renderer = await context.newCDPSession(subject)
  const browserSession = await browser.newBrowserCDPSession()
  // Scalar counters only: never retain receipt bodies, URLs, requests or responses in this probe.
  const counts = { receipts: 0, edits: 0 }
  subject.on("request", (request) => {
    const url = new URL(request.url())
    if (url.pathname === "/api/image-edit/receipt" && request.method() === "GET") counts.receipts++
    if (url.pathname === "/api/image-edit" && request.method() === "POST") counts.edits++
  })
  const sample = async (cycle: number, phase: string) => {
    await renderer.send("HeapProfiler.collectGarbage")
    const heap = await renderer.send("Runtime.getHeapUsage")
    const dom = await renderer.send("Memory.getDOMCounters")
    const processes = await browserSession.send("SystemInfo.getProcessInfo")
    const ids = processes.processInfo.map((process) => process.id)
    expect(ids.length).toBeGreaterThan(0)
    expect(ids.every((id) => Number.isSafeInteger(id) && id > 0)).toBe(true)
    const memoryJSON =
      process.platform === "win32"
        ? (
            await execute(
              "powershell.exe",
              [
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                // A transient Chromium utility may exit between CDP enumeration and the OS sample.
                `Get-Process -ErrorAction Stop | Where-Object Id -in @(${ids.join(",")}) | Select-Object Id,ProcessName,WorkingSet64,PrivateMemorySize64 | ConvertTo-Json -Compress`,
              ],
              { timeout: 20_000 },
            )
          ).stdout
        : undefined
    if (process.platform === "win32") expect(memoryJSON?.trim().length).toBeGreaterThan(0)
    const document = await subject.evaluate(() => ({
      origin: performance.timeOrigin,
      url: location.href,
      marks: performance.getEntriesByType("mark").filter((mark) => mark.name.startsWith("acceptance:blob:")).length,
    }))
    expect(document.marks).toBe(0)
    await appendFile(
      file,
      JSON.stringify({
        cycle,
        phase,
        timestamp: new Date().toISOString(),
        heap,
        dom,
        processes,
        memoryJSON,
        document,
        counts: { ...counts },
      }) + "\n",
    )
    return document.origin
  }
  try {
    await subject.route(/^https?:\/\//, (route) =>
      new URL(route.request().url()).origin === new URL(page.url()).origin ? route.continue() : route.abort(),
    )
    await appendFile(
      file,
      JSON.stringify({
        kind: "scope",
        scenario,
        cycles,
        cycleMs,
        nativeDumps: process.env.IMAGE_ACCEPTANCE_MEMORY_DUMPS === "1",
        browser: browser.version(),
        platform: process.platform,
        source:
          "Fresh context with isolated fixture storage state; no URL wrappers or heap snapshots; original setup page closed before sampling",
        samples:
          "Baseline and returned cycles 10/30/final, plus target-loaded and editor-open (when applicable) at 10/final; forced GC only at these checkpoints",
        limitations:
          "Playwright selectors, browser caches, resource timing and routing remain. WorkingSet64 is not RSS, private bytes are not exclusively image/native allocation. Browser/GPU/network processes can be shared across contexts. No URL-revocation assertion in this probe; separate lifecycle test owns it. No timing/memory thresholds.",
      }) + "\n",
    )
    await subject.goto(page.url())
    const cards = subject.locator('[data-component="image-edit-result"]')
    const editor = subject.locator('[data-component="masked-image-editor"]')
    const original = subject.getByRole("button", { name: "original.png", exact: true })
    await expect(original).toBeEnabled()
    // Remove the setup document (which generated the large images) from renderer observations.
    await page.close()
    const origin = await sample(0, "baseline-returned")
    const started = performance.now()
    const schedule: { cycle: number; workFinishedMs: number; returnedMs: number; deadlineMs: number }[] = []
    for (const cycle of Array.from({ length: cycles }, (_, index) => index + 1)) {
      const before = counts.receipts
      await subject
        .getByRole("button", {
          name:
            scenario === "navigation"
              ? /Memory control session image-acceptance-project/
              : /Large receipt session image-acceptance-project/,
        })
        .click()
      await expect(cards).toHaveCount(scenario === "navigation" ? 0 : 4)
      if (scenario === "navigation") {
        await expect(original).toHaveCount(0)
        await expect(subject.locator('[data-action="prompt-attach"]')).toBeEnabled()
      }
      if (scenario !== "navigation")
        for (const index of [0, 1, 2, 3])
          await expect(cards.getByRole("img", { name: `large receipt ${index}`, exact: true })).toHaveJSProperty(
            "naturalWidth",
            2048,
          )
      if (cycle === 10 || cycle === cycles) expect(await sample(cycle, "target-loaded")).toBe(origin)
      if (scenario === "editor") {
        await cards.getByRole("img", { name: "large receipt 3", exact: true }).click()
        await expect(editor.getByRole("button", { name: "Paint area to edit", exact: true })).toBeEnabled()
        await expect(editor.locator("canvas")).toBeVisible()
        if (cycle === 10 || cycle === cycles) expect(await sample(cycle, "editor-open")).toBe(origin)
        await subject.keyboard.press("Escape")
        await expect(editor).toHaveCount(0)
      }
      await subject.getByRole("button", { name: /Original acceptance session image-acceptance-project/ }).click()
      await expect(cards).toHaveCount(0)
      await expect(original).toBeEnabled()
      expect(counts.receipts - before).toBe(scenario === "navigation" ? 0 : 4)
      expect(counts.edits).toBe(0)
      const workFinishedMs = performance.now() - started
      // Explicit workload pacing, never a substitute for the readiness assertions above.
      if (cycleMs) await setTimeout(Math.max(0, cycle * cycleMs - workFinishedMs))
      schedule.push({ cycle, workFinishedMs, returnedMs: performance.now() - started, deadlineMs: cycle * cycleMs })
      if ([10, 30, cycles].includes(cycle)) expect(await sample(cycle, "returned")).toBe(origin)
    }
    expect(counts.receipts).toBe(scenario === "navigation" ? 0 : cycles * 4)
    await appendFile(file, JSON.stringify({ kind: "schedule", started, cycleMs, schedule }) + "\n")
    if (process.env.IMAGE_ACCEPTANCE_MEMORY_OWNER) {
      const { diagnoseReceiptImageOwner } = await import("./receipt-image-owner")
      await diagnoseReceiptImageOwner(subject, browserSession, testInfo, state.imageData, async (phase) => {
        await sample(cycles, phase)
        expect(counts.edits).toBe(0)
        expect(counts.receipts).toBe(scenario === "navigation" ? 0 : cycles * 4)
      })
    }
    if (process.env.IMAGE_ACCEPTANCE_MEMORY_DUMPS === "1" && !process.env.IMAGE_ACCEPTANCE_MEMORY_OWNER) {
      const { diagnoseReceiptNativeMemory } = await import("./receipt-native-memory")
      await diagnoseReceiptNativeMemory(browserSession, testInfo, async (phase) => {
        expect(await sample(cycles, phase)).toBe(origin)
        expect(counts.edits).toBe(0)
        expect(counts.receipts).toBe(scenario === "navigation" ? 0 : cycles * 4)
      })
    }
  } finally {
    await renderer.detach()
    await browserSession.detach()
    await context.close()
    await testInfo.attach(`receipt-memory-${scenario}`, { path: file, contentType: "application/x-ndjson" })
  }
}
