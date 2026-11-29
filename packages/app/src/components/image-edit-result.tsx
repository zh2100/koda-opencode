import { createEffect, createResource, onCleanup, Show } from "solid-js"
import { ClientError } from "@opencode-ai/client"
import { Button } from "@opencode-ai/ui/button"
import { useImageEditor } from "./dialog-image-edit"
import { useSDK } from "@/context/sdk"
import { useSync } from "@/context/sync"
import { useLanguage } from "@/context/language"
import { useServerSDK } from "@/context/server-sdk"
import type { SessionImageEditResult } from "@/utils/protocol-types"
import { imageBytes } from "@/utils/image-bytes"

export function ImageEditResult(props: { message: SessionImageEditResult; onSizeChange?: () => void }) {
  const sdk = useSDK()
  const server = useServerSDK()
  const language = useLanguage()
  const sync = useSync()
  const edit = useImageEditor(() => props.message.sessionID)
  const lifetime = new AbortController()
  const urls = new Set<string>()
  const recovery = { epoch: 0, attempt: 0 }
  onCleanup(() => {
    lifetime.abort()
    urls.forEach((url) => URL.revokeObjectURL(url))
  })
  const [image, actions] = createResource(
    () => props.message,
    async (message) => {
      recovery.attempt = recovery.epoch
      const session = sync().session.get(message.sessionID)
      const receipt = await sdk().api.imageEdit.receipt(
        {
          id: message.editID,
          scopeType: "session",
          scopeID: message.sessionID,
          location: { directory: session?.directory ?? sdk().directory, workspace: session?.workspaceID },
        },
        { signal: lifetime.signal },
      )
      lifetime.signal.throwIfAborted()
      if (!receipt.result || receipt.result.messageID !== message.id) throw new Error("Receipt unavailable")
      const bytes = imageBytes(receipt.result.data)
      const src = URL.createObjectURL(new Blob([bytes], { type: receipt.result.mime }))
      urls.forEach((url) => URL.revokeObjectURL(url))
      urls.clear()
      urls.add(src)
      return { src, mime: receipt.result.mime, editID: message.editID, sessionID: message.sessionID }
    },
  )
  const retry = () => {
    if (navigator.onLine === false || image.state !== "errored") return
    if (!(image.error instanceof ClientError) || image.error.reason !== "Transport") return
    void actions.refetch()
  }
  const recover = () => {
    recovery.epoch++
    retry()
  }
  window.addEventListener("online", recover)
  onCleanup(() => window.removeEventListener("online", recover))
  createEffect(() => {
    onCleanup(server().event.onRecovery(recover))
  })
  createEffect(() => {
    // Connectivity can recover before an in-flight fetch settles with its transport error.
    if (image.state !== "errored" || recovery.attempt === recovery.epoch) return
    retry()
  })
  return (
    <section data-component="image-edit-result" class="flex flex-col gap-3 p-4" dir="auto">
      <p class="text-12-medium text-text-weak">{language.t("imageEdit.published")}</p>
      <p class="whitespace-pre-wrap break-words">
        <bdi>{props.message.prompt}</bdi>
      </p>
      <Show when={image.error}>
        <p role="alert">{language.t("imageEdit.readFailed")}</p>
        <Button onClick={() => actions.refetch()}>{language.t("imageEdit.reload")}</Button>
      </Show>
      <Show when={!image.error && image()}>
        {(value) => (
          <>
            <button
              type="button"
              class="self-start max-w-full"
              onClick={() => edit(value())}
              aria-label={language.t("imageEdit.title")}
            >
              <img
                src={value().src}
                alt={props.message.prompt}
                class="max-w-full max-h-[600px] object-contain"
                onLoad={() => props.onSizeChange?.()}
              />
            </button>
            <div class="flex gap-2">
              <Button onClick={() => edit(value())}>{language.t("imageEdit.title")}</Button>
              <a href={value().src} download={`${props.message.editID}.png`}>
                {language.t("imageEdit.download")}
              </a>
            </div>
          </>
        )}
      </Show>
    </section>
  )
}
