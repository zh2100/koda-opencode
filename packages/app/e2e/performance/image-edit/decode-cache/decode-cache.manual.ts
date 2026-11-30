import { expect, test } from "@playwright/test"
import { appendFile } from "node:fs/promises"
import { execFile } from "node:child_process"
import { promisify } from "node:util"
import { diagnoseReceiptNativeMemory } from "../receipt-native-memory"

for (const mode of ["unique", "stable", "elements"]) {
  test(`standalone decoded images: ${mode}`, async ({ page, browser }, testInfo) => {
    const cycles = Number(process.env.DECODE_CACHE_CYCLES ?? 120)
    if (!Number.isSafeInteger(cycles) || cycles < 30 || cycles > 200) throw new Error("Invalid decode cache cycles")
    const renderer = await page.context().newCDPSession(page)
    const session = await browser.newBrowserCDPSession()
    const execute = promisify(execFile)
    const file = testInfo.outputPath("decode-cache.jsonl")
    const errors: string[] = []
    page.on("pageerror", (error) => errors.push(error.message))
    await page.goto("/")
    await expect(page.getByRole("heading", { name: "Decoded image cache reproduction" })).toBeVisible()
    await page.getByRole("combobox", { name: "Resource reuse" }).selectOption(mode)
    await page.getByRole("button", { name: "Prepare synthetic PNG" }).click()
    await expect(page.getByRole("button", { name: "Show four images" })).toBeEnabled()
    const started = performance.now()
    const state = () =>
      page
        .getByRole("status", { name: "State" })
        .textContent()
        .then((text) => (text === "unprepared" ? { status: "unprepared" } : JSON.parse(text ?? "null")))
    await appendFile(
      file,
      JSON.stringify({
        kind: "scope",
        mode,
        cycles,
        browser: browser.version(),
        variant: process.env.DECODE_CACHE_BROWSER ?? "bundled-default",
        browserVersion: await session.send("Browser.getVersion"),
        browserCommand: await session.send("Browser.getBrowserCommandLine"),
        systemInfo: await session.send("SystemInfo.getInfo"),
        runtime: { version: process.version, versions: process.versions },
        platform: process.platform,
        viewport: page.viewportSize(),
        source:
          "Standalone static HTML; no App, Server, SDK, database, suppliers, URL wrappers, HTTP routing, video or Playwright trace. Memory-infra, screenshots, GC, locator operations and OS sampling remain.",
      }) + "\n",
    )
    const batch = async (from: number, to: number) => {
      for (const cycle of Array.from({ length: to - from + 1 }, (_, index) => index + from)) {
        await page.getByRole("button", { name: "Show four images" }).click()
        await expect(page.getByRole("button", { name: "Remove images" })).toBeEnabled()
        await expect(page.getByRole("img")).toHaveCount(4)
        for (const index of [0, 1, 2, 3])
          await expect(page.getByRole("img", { name: `Synthetic image ${index}`, exact: true })).toHaveJSProperty(
            "naturalWidth",
            2048,
          )
        await renderer.send("Page.captureScreenshot", { format: "png" })
        await page.getByRole("button", { name: "Remove images" }).click()
        await expect(page.getByRole("img")).toHaveCount(0)
        const value = await state()
        expect(value).toMatchObject({
          mode,
          cycle,
          status: "removed",
          images: 0,
          created: mode === "unique" ? cycle * 4 : 4,
          revoked: mode === "unique" ? cycle * 4 : 0,
        })
        await appendFile(
          file,
          JSON.stringify({ kind: "cycle", elapsedMs: performance.now() - started, ...value }) + "\n",
        )
      }
    }
    try {
      await diagnoseReceiptNativeMemory(
        session,
        testInfo,
        async (phase) => {
          await renderer.send("HeapProfiler.collectGarbage")
          const heap = await renderer.send("Runtime.getHeapUsage")
          const dom = await renderer.send("Memory.getDOMCounters")
          const processes = await session.send("SystemInfo.getProcessInfo")
          const ids = processes.processInfo.map((process) => process.id)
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
                      // CDP children may exit before the OS query. Preserve partial counters and record missing IDs below.
                      `$items = @(Get-Process -Id ${ids.join(",")} -ErrorAction SilentlyContinue); if ($items.Count -eq 0) { throw 'No browser process counters' }; $items | Select-Object Id,ProcessName,WorkingSet64,PrivateMemorySize64 | ConvertTo-Json -Compress; exit 0`,
                    ],
                    { timeout: 20_000 },
                  )
                ).stdout
              : undefined
          const snapshot = await page.evaluate(() => ({
            origin: performance.timeOrigin,
            url: location.href,
            images: document.images.length,
          }))
          await appendFile(
            file,
            JSON.stringify({
              kind: "sample",
              phase,
              elapsedMs: performance.now() - started,
              heap,
              dom,
              processes,
              memoryJSON,
              memoryMissingIDs: memoryJSON
                ? ids.filter((id) => ![JSON.parse(memoryJSON)].flat().some((counter) => counter.Id === id))
                : undefined,
              document: snapshot,
              state: await state(),
            }) + "\n",
          )
          expect(errors).toEqual([])
        },
        [
          { phase: "baseline" },
          ...[1, 10, 30, 60, cycles]
            .filter((value, index, all) => value <= cycles && all.indexOf(value) === index)
            .map((end, index, all) => ({
              phase: `removed-${end}`,
              prepare: () => batch(index ? all[index - 1] + 1 : 1, end),
            })),
          {
            phase: "released",
            prepare: async () => {
              await page.getByRole("button", { name: "Release retained resources" }).click()
              expect(await state()).toMatchObject({
                status: "released",
                cycle: cycles,
                images: 0,
                created: mode === "unique" ? cycles * 4 : 4,
                revoked: mode === "unique" ? cycles * 4 : 4,
              })
            },
          },
          {
            phase: "http-cache-cleared",
            prepare: async () => {
              await renderer.send("Network.clearBrowserCache")
            },
          },
          { phase: "pressure", pressure: true },
          {
            phase: "document-replaced",
            prepare: async () => {
              await page.reload()
              await expect(page.getByRole("button", { name: "Prepare synthetic PNG" })).toBeEnabled()
              await expect(page.getByRole("status", { name: "State" })).toHaveText("unprepared")
              await expect(page.getByRole("img")).toHaveCount(0)
            },
          },
        ],
      )
    } finally {
      await renderer.detach()
      await session.detach()
      await testInfo.attach("decode-cache-samples", { path: file, contentType: "application/x-ndjson" })
    }
  })
}
