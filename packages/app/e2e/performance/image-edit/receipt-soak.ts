import { expect, type APIRequestContext, type Browser, type Page, type Request, type TestInfo } from "@playwright/test"
import { appendFile } from "node:fs/promises"
import { closeSync, openSync, writeSync } from "node:fs"
import { execFile } from "node:child_process"
import { promisify } from "node:util"

// Manual resource-lifecycle diagnostic: forced GC and OS sampling are not timing benchmarks.
export async function runReceiptSoak(
  page: Page,
  browser: Browser,
  request: APIRequestContext,
  testInfo: TestInfo,
  cycles: number,
  directory: string,
) {
  const probe = process.env.IMAGE_ACCEPTANCE_SOAK_PROBE ?? "cumulative"
  if (probe !== "cumulative" && probe !== "bounded") throw new Error("Invalid soak probe")
  const snapshots = process.env.IMAGE_ACCEPTANCE_HEAP_SNAPSHOTS === "1"
  const renderer = await page.context().newCDPSession(page)
  const browserSession = await browser.newBrowserCDPSession()
  const execute = promisify(execFile)
  const file = testInfo.outputPath("receipt-soak.jsonl")
  const cards = page.locator('[data-component="image-edit-result"]')
  const editor = page.locator('[data-component="masked-image-editor"]')
  // The seeded original session can already contain saved edits in a serial suite.
  const id = `ses_soak_return_${crypto.randomUUID().replaceAll("-", "")}`
  const params = { "location[directory]": directory }
  expect((await request.post("/api/session", { params, data: { id, location: { directory } } })).ok()).toBe(true)
  expect((await request.patch(`/api/session/${id}`, { params, data: { title: "Receipt soak control" } })).ok()).toBe(true)
  const control = page.getByRole("button", { name: /Receipt soak control image-acceptance-project/ })
  await control.click()
  await expect(page).toHaveURL(new RegExp(`/session/${id}$`))
  await expect(cards).toHaveCount(0)
  const origin = await page.evaluate(() => performance.timeOrigin)
  const baselineURLs = await page.evaluate(() =>
    performance
      .getEntriesByType("mark")
      .filter((entry) => entry.name.startsWith("acceptance:blob:create:"))
      .map((entry) => entry.name.replace("acceptance:blob:create:", "")),
  )
  const reads: string[] = []
  // Use the request event only to count authenticated GETs, without retaining response bodies.
  const onReceipt = (request: Request) => {
    if (new URL(request.url()).pathname === "/api/image-edit/receipt" && request.method() === "GET")
      reads.push(request.url())
  }
  page.on("request", onReceipt)
  const snapshot = async (phase: string) => {
    if (!snapshots) return
    const path = testInfo.outputPath(`receipt-${phase}.heapsnapshot`)
    const file = openSync(path, "wx")
    const chunk = (event: { chunk: string }) => writeSync(file, event.chunk)
    renderer.on("HeapProfiler.addHeapSnapshotChunk", chunk)
    try {
      await renderer.send("HeapProfiler.takeHeapSnapshot", { reportProgress: false })
    } finally {
      renderer.off("HeapProfiler.addHeapSnapshotChunk", chunk)
      closeSync(file)
    }
    await testInfo.attach(`receipt-${phase}`, { path, contentType: "application/json" })
  }
  const sample = async (cycle: number, phase: string) => {
    await renderer.send("HeapProfiler.collectGarbage")
    const heap = await renderer.send("Runtime.getHeapUsage")
    const dom = await renderer.send("Memory.getDOMCounters")
    const processes = await browserSession.send("SystemInfo.getProcessInfo")
    const processIDs = processes.processInfo.map((process) => process.id)
    expect(processIDs.every((id) => Number.isSafeInteger(id) && id > 0)).toBe(true)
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
                `Get-Process -ErrorAction Stop | Where-Object Id -in @(${processIDs.join(",")}) | Select-Object Id,ProcessName,WorkingSet64,PrivateMemorySize64 | ConvertTo-Json -Compress`,
              ],
              { timeout: 20_000 },
            )
          ).stdout
        : undefined
    if (process.platform === "win32") expect(memoryJSON?.trim().length).toBeGreaterThan(0)
    const blobs = await page.evaluate((baseline) => {
      const marks = performance.getEntriesByType("mark")
      const revoked = new Set(
        marks
          .filter((entry) => entry.name.startsWith("acceptance:blob:revoke:"))
          .map((entry) => entry.name.replace("acceptance:blob:revoke:", "")),
      )
      const created = marks
        .filter((entry) => entry.name.startsWith("acceptance:blob:create:"))
        .map((entry) => entry.name.replace("acceptance:blob:create:", ""))
        .filter((url) => !baseline.includes(url))
      return {
        marks: marks.length,
        created: created.length,
        revoked: created.filter((url) => revoked.has(url)).length,
        active: created.filter((url) => !revoked.has(url)),
      }
    }, baselineURLs)
    const record = {
      cycle,
      phase,
      timestamp: new Date().toISOString(),
      origin: await page.evaluate(() => performance.timeOrigin),
      heap,
      dom,
      processes,
      memoryJSON,
      blobs,
      receiptReads: reads.length,
    }
    expect(record.origin).toBe(origin)
    await appendFile(file, JSON.stringify(record) + "\n")
    return record
  }
  try {
    await appendFile(
      file,
      JSON.stringify({
        kind: "scope",
        cycles,
        probe,
        snapshots,
        platform: process.platform,
        browser: browser.version(),
        cards: 4,
        dimensions: [2048, 2048],
        note: "Same document, same empty/control session on return. GC forced at each phase. WorkingSet64 is Windows resident working set, not RSS or exclusively image memory; private bytes include native allocations. Processes belong to this launched browser, roles may change. Four identical PNG payloads, distinct receipts. No performance/memory thresholds.",
        blobCounts:
          probe === "bounded"
            ? "Per-cycle after first return; diagnostic marks cleared only after assertions"
            : "Cumulative since baseline",
      }) + "\n",
    )
    await sample(0, "baseline-returned")
    await snapshot("baseline")
    for (const cycle of Array.from({ length: cycles }, (_, index) => index + 1)) {
      const before = reads.length
      await page.getByRole("button", { name: /Large receipt session image-acceptance-project/ }).click()
      await expect(cards).toHaveCount(4)
      for (const index of [0, 1, 2, 3])
        await expect(cards.getByRole("img", { name: `large receipt ${index}`, exact: true })).toHaveJSProperty(
          "naturalWidth",
          2048,
        )
      await sample(cycle, "loaded")
      await cards.getByRole("img", { name: "large receipt 3", exact: true }).click()
      await expect(editor.getByRole("button", { name: "Paint area to edit", exact: true })).toBeEnabled()
      await expect(editor.locator("canvas")).toBeVisible()
      await sample(cycle, "editor-open")
      await page.keyboard.press("Escape")
      await expect(editor).toHaveCount(0)
      await sample(cycle, "editor-closed")
      await control.click()
      await expect(page).toHaveURL(new RegExp(`/session/${id}$`))
      await expect(cards).toHaveCount(0)
      await expect(page.locator('[data-action="prompt-attach"]')).toBeEnabled()
      await expect
        .poll(() =>
          page.evaluate((baseline) => {
            const marks = performance.getEntriesByType("mark")
            const revoked = new Set(
              marks
                .filter((entry) => entry.name.startsWith("acceptance:blob:revoke:"))
                .map((entry) => entry.name.replace("acceptance:blob:revoke:", "")),
            )
            return marks
              .filter((entry) => entry.name.startsWith("acceptance:blob:create:"))
              .map((entry) => entry.name.replace("acceptance:blob:create:", ""))
              .filter((url) => !baseline.includes(url) && !revoked.has(url)).length
          }, baselineURLs),
        )
        .toBe(0)
      const returned = await sample(cycle, "returned")
      expect(returned.blobs.active).toEqual([])
      // The editor reuses the card's blob; opening it must not fetch the receipt again.
      expect(reads.length - before).toBe(4)
      // Bound only our diagnostic history, after the lifecycle assertions have consumed it.
      if (probe === "bounded")
        await page.evaluate(() => {
          performance
            .getEntriesByType("mark")
            .filter((entry) => entry.name.startsWith("acceptance:blob:"))
            .forEach((entry) => performance.clearMarks(entry.name))
        })
      if (cycle === 10) await snapshot("warm-10")
    }
    await snapshot("final")
  } finally {
    page.off("request", onReceipt)
    await renderer.detach()
    await browserSession.detach()
    await testInfo.attach("receipt-soak", { path: file, contentType: "application/x-ndjson" })
  }
}
