import { expect, type CDPSession, type Page, type TestInfo } from "@playwright/test"
import { writeFile } from "node:fs/promises"
import { diagnoseReceiptNativeMemory } from "./receipt-native-memory"

declare global {
  interface Window {
    imageOwner?: {
      mode: string
      blob: Blob | null
      urls: string[]
      created: number
      revoked: number
      images: HTMLImageElement[]
    }
  }
}

// Deliberately removes the application document: attribution control, not product acceptance.
export async function diagnoseReceiptImageOwner(
  page: Page,
  session: CDPSession,
  testInfo: TestInfo,
  imageData: string,
  observe: (phase: string) => Promise<void>,
) {
  const mode = process.env.IMAGE_ACCEPTANCE_MEMORY_OWNER
  if (mode !== "unique" && mode !== "stable" && mode !== "elements") throw new Error("Invalid image owner mode")
  const url = new URL("/__image-owner", page.url()).href
  const renderer = await page.context().newCDPSession(page)
  const rows: { cycle: number; created: number; revoked: number; images: number; mode: string }[] = []
  await page.route(url, (route) =>
    route.fulfill({
      contentType: "text/html",
      body: '<!doctype html><title>Image owner control</title><main aria-label="Image owner control">Image owner control</main>',
    }),
  )
  const batch = async (from: number, to: number) => {
    for (const cycle of Array.from({ length: to - from + 1 }, (_, index) => index + from)) {
      await page.evaluate(() => {
        const control = window.imageOwner
        if (!control) throw new Error("Image owner state missing")
        const main = document.querySelector("main")
        if (!main) throw new Error("Control main missing")
        const blob = control.blob
        if (!blob) throw new Error("Image owner blob missing")
        const urls =
          control.mode !== "unique"
            ? control.urls
            : Array.from({ length: 4 }, () => URL.createObjectURL(new Blob([blob], { type: "image/png" })))
        if (control.mode === "unique") control.created += urls.length
        const images =
          control.mode === "elements" && control.images.length
            ? control.images
            : urls.map((src: string, index: number) => {
                const image = new Image()
                image.alt = `Control image ${index}`
                image.width = 300
                image.height = 300
                image.src = src
                return image
              })
        if (control.mode === "elements") control.images = images
        main.replaceChildren(...images)
      })
      await expect(page.getByRole("img")).toHaveCount(4)
      for (const index of [0, 1, 2, 3])
        await expect(page.getByRole("img", { name: `Control image ${index}`, exact: true })).toHaveJSProperty(
          "naturalWidth",
          2048,
        )
      // A compositor screenshot forces an actual rendered control, not decode-only img objects.
      await renderer.send("Page.captureScreenshot", { format: "png" })
      await page.evaluate(() => {
        const control = window.imageOwner
        if (!control) throw new Error("Image owner state missing")
        const images = Array.from(document.images)
        const urls = images.map((image) => image.src)
        images.forEach((image) => image.remove())
        if (control.mode === "unique")
          urls.forEach((url) => {
            URL.revokeObjectURL(url)
            control.revoked++
          })
      })
      await expect(page.getByRole("img")).toHaveCount(0)
      rows.push(
        await page.evaluate((cycle) => {
          const control = window.imageOwner
          if (!control) throw new Error("Image owner state missing")
          return {
            cycle,
            created: control.created,
            revoked: control.revoked,
            images: document.images.length,
            mode: control.mode,
          }
        }, cycle),
      )
    }
  }
  try {
    await diagnoseReceiptNativeMemory(session, testInfo, observe, [
      { phase: "owner-app-returned" },
      {
        phase: "owner-document-replaced",
        prepare: async () => {
          await page.goto(url)
          await expect(page.getByRole("main", { name: "Image owner control" })).toBeVisible()
          await expect(page).toHaveTitle("Image owner control")
          await page.evaluate(
            ({ mode, imageData }) => {
              const binary = atob(imageData)
              const bytes = new Uint8Array(binary.length)
              for (let index = 0; index < binary.length; index++) bytes[index] = binary.charCodeAt(index)
              const blob = new Blob([bytes], { type: "image/png" })
              const urls = mode !== "unique" ? Array.from({ length: 4 }, () => URL.createObjectURL(blob)) : []
              window.imageOwner = { mode, blob, urls, created: urls.length, revoked: 0, images: [] }
            },
            { mode, imageData },
          )
        },
      },
      { phase: "owner-plain-1", prepare: () => batch(1, 1) },
      { phase: "owner-plain-10", prepare: () => batch(2, 10) },
      { phase: "owner-plain-30", prepare: () => batch(11, 30) },
      {
        phase: "owner-urls-revoked",
        prepare: async () => {
          await page.evaluate(() => {
            const control = window.imageOwner
            if (!control) throw new Error("Image owner state missing")
            control.urls.forEach((url: string) => {
              URL.revokeObjectURL(url)
              control.revoked++
            })
            control.urls = []
            control.blob = null
            control.images = []
          })
        },
      },
      { phase: "owner-plain-pressure", pressure: true },
      {
        phase: "owner-final-document-replaced",
        prepare: async () => {
          await page.reload()
          await expect(page.getByRole("main", { name: "Image owner control" })).toBeVisible()
          await expect(page).toHaveTitle("Image owner control")
          await expect(page.getByRole("img")).toHaveCount(0)
        },
      },
    ])
    expect(rows).toHaveLength(30)
    expect(rows.every((row) => row.images === 0)).toBe(true)
    expect(rows[29].created).toBe(mode === "unique" ? 120 : 4)
    expect(rows[29].revoked).toBe(mode === "unique" ? 120 : 0)
  } finally {
    await renderer.detach()
    await writeFile(testInfo.outputPath("receipt-image-owner.json"), JSON.stringify({ mode, rows }, null, 2) + "\n")
  }
}
