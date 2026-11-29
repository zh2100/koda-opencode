import { expect, test } from "bun:test"
import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { createDesktopDraftStore } from "./draft-store"

test("scoped receipts survive process exit without flushing or closing the draft store", () => {
  const dir = mkdtempSync(join(tmpdir(), "image-edit-receipts-"))
  const file = join(dir, "drafts.sqlite")
  try {
    const run = (code: string) => {
      const result = Bun.spawnSync([process.execPath, "-e", `
        import {createDesktopDraftStore} from "./draft-store.ts";
        const store = createDesktopDraftStore(process.env.RECEIPT_TEST_DB);
        ${code}
      `], { cwd: import.meta.dir, env: { ...process.env, RECEIPT_TEST_DB: file } })
      expect(result.exitCode).toBe(0)
      return result.stdout.toString().trim()
    }
    run(`store.receiptAdd("original", "a"); store.receiptAdd("original", "b");
         store.receiptAdd("original", "a"); store.receiptAdd("other", "a"); process.exit(0)`)
    expect(run(`console.log(JSON.stringify(store.receiptList("original"))); store.receiptRemove("original", "a")`)).toBe('["a","b"]')
    expect(run(`console.log(JSON.stringify([store.receiptList("original"), store.receiptList("other")]))`)).toBe('[["b"],["a"]]')
  } finally {
    rmSync(dir, { recursive: true })
  }
})

test("flushes the latest buffered draft and stores blobs", () => {
  const store = createDesktopDraftStore(":memory:")
  store.set("prompt", "first")
  store.set("prompt", "latest")
  expect(store.get("prompt")).toBe("latest")
  store.flush()
  expect(store.get("prompt")).toBe("latest")

  const bytes = new TextEncoder().encode("image")
  const id = store.putBlob(bytes)
  expect(store.getBlob(id)).toEqual(bytes)
  store.close()
})
