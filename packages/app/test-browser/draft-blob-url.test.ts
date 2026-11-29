import { resolveObjectURL } from "node:buffer"
import { expect, test } from "bun:test"
import { createEffect, createRoot } from "solid-js"
import { createStore } from "solid-js/store"
import { createDraftAttachmentURLs, createDraftBlobURL } from "@/utils/draft-blob-url"
import { blobDataUrl, createBlobReference, createDraftStore, type BlobReference } from "@/utils/draft-store"
import { normalizePromptHistoryEntry, prependHistoryEntry } from "@/components/prompt-input/history"

test("visible consumers own separate URLs and history can recreate a removed attachment", async () => {
  const documents = new Map<string, string>()
  const blobs = new Map<string, Blob>()
  const store = createDraftStore({
    get: async (key) => documents.get(key) ?? null,
    set: async (key, value) => void documents.set(key, value),
    remove: async (key) => void documents.delete(key),
    putBlob: async (blob) => {
      blobs.set("image", blob)
      return "image"
    },
    getBlob: async (id) => blobs.get(id) ?? null,
  })
  const blob = await store.putBlob(new Blob(["saved bytes"], { type: "image/png" }))
  expect(blob.url).toBe("")
  await store.setItem(
    "history",
    JSON.stringify(
      prependHistoryEntry([], [{ type: "image", id: "attachment", filename: "saved.png", mime: "image/png", blob }]),
    ),
  )
  const history = normalizePromptHistoryEntry(JSON.parse((await store.getItem("history")) ?? "[]")[0])
  const saved = history.prompt.find((part) => part.type === "image")
  if (!saved) throw new Error("Missing history attachment")
  expect(saved.blob).toEqual({ id: "image", url: "" })

  const attachment = await display(blob, store)
  const editor = await display(blob, store)
  expect(attachment.url).not.toBe(editor.url)
  attachment.dispose()
  expect(resolveObjectURL(attachment.url)).toBeUndefined()
  expect(await resolveObjectURL(editor.url)?.text()).toBe("saved bytes")
  expect(await blobDataUrl(blob, "image/png", store)).toBe("data:image/png;base64,c2F2ZWQgYnl0ZXM=")
  editor.dispose()
  expect(resolveObjectURL(editor.url)).toBeUndefined()

  const restored = await display(saved.blob, store)
  expect(restored.url).not.toBe(attachment.url)
  expect(await resolveObjectURL(restored.url)?.text()).toBe("saved bytes")
  restored.dispose()
  expect(resolveObjectURL(restored.url)).toBeUndefined()
})

test("removing a visible attachment releases its URL without invalidating temporary recovery", async () => {
  const blob = await createBlobReference(new Blob(["temporary"], { type: "image/png" }))
  await new Promise<void>((resolve, reject) => {
    createRoot((dispose) => {
      const [state, setState] = createStore({ attachments: [{ blob }] })
      const visible = createDraftAttachmentURLs(() => state.attachments)
      createEffect(() => {
        const url = visible()[0]?.blob.url
        if (!url) return
        void (async () => {
          expect(await resolveObjectURL(url)?.text()).toBe("temporary")
          setState("attachments", [])
          expect(visible()).toEqual([])
          expect(resolveObjectURL(url)).toBeUndefined()
          expect(await blobDataUrl(blob, "image/png")).toBe("data:image/png;base64,dGVtcG9yYXJ5")
        })().then(
          () => {
            dispose()
            resolve()
          },
          (error) => {
            dispose()
            reject(error)
          },
        )
      })
    })
  })
})

test("a blob read finishing after its consumer is disposed does not publish a URL", async () => {
  const read = Promise.withResolvers<Blob | null>()
  const finished = Promise.withResolvers<void>()
  const store = createDraftStore({
    get: async () => null,
    set: async () => undefined,
    remove: async () => undefined,
    putBlob: async () => "late",
    getBlob: async () => {
      const data = await read.promise
      finished.resolve()
      return data
    },
  })
  const consumer = createRoot((dispose) => ({
    url: createDraftBlobURL({ id: "late", url: "" }, store),
    dispose,
  }))
  expect(consumer.url.loading).toBe(true)
  consumer.dispose()
  read.resolve(new Blob(["late bytes"]))
  await finished.promise
  await Promise.resolve()
  await Promise.resolve()
  expect(consumer.url()).toBeUndefined()
})

function display(blob: BlobReference, store?: Parameters<typeof createDraftBlobURL>[1]) {
  return new Promise<{ url: string; dispose: () => void }>((resolve) => {
    createRoot((dispose) => {
      const url = createDraftBlobURL(blob, store)
      createEffect(() => {
        const value = url()
        if (value) resolve({ url: value, dispose })
      })
    })
  })
}
