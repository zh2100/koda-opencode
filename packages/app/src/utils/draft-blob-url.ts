import { createMemo, createResource, mapArray, onCleanup, type Accessor } from "solid-js"
import { readDraftBlob, type BlobReference, type DraftStore } from "./draft-store"

// URLs belong to a visible consumer, not to the durable draft or shared history.
export function createDraftBlobURL(blob: BlobReference, store?: DraftStore) {
  const lifetime = new AbortController()
  const urls = new Set<string>()
  onCleanup(() => {
    lifetime.abort()
    urls.forEach((url) => URL.revokeObjectURL(url))
  })
  const [url] = createResource(async () => {
    const data = await readDraftBlob(blob, store)
    if (lifetime.signal.aborted) return
    const result = URL.createObjectURL(data)
    urls.add(result)
    return result
  })
  return url
}

export function createDraftAttachmentURLs<T extends { blob: BlobReference }>(
  attachments: Accessor<T[]>,
  store?: DraftStore,
) {
  const items = mapArray(attachments, (attachment) => {
    const url = createDraftBlobURL(attachment.blob, store)
    return createMemo(() => ({ ...attachment, blob: { ...attachment.blob, url: url() ?? "" } }))
  })
  return createMemo(() => items().map((item) => item()))
}
