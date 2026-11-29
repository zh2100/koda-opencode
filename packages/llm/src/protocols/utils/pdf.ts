import { Buffer } from "node:buffer"
import { Effect } from "effect"
import { InvalidRequestReason, LLMError, type LLMRequest, type MediaPart } from "../../schema"
import { IMAGE_MIMES, validateMedia } from "../shared"

const pdfMimes = new Set(["application/pdf"])
const userMimes = new Set([...IMAGE_MIMES, ...pdfMimes])
export const isPDF = (part: MediaPart) => part.mediaType.toLowerCase() === "application/pdf"
const hasPDF = (request: LLMRequest) =>
  request.messages.some(
    (message) => message.role === "user" && message.content.some((part) => part.type === "media" && isPDF(part)),
  )

export const invalidAttachment = (category: "encoding" | "source" | "budget" | "mime") =>
  new LLMError({
    module: "PDF",
    method: "validate",
    reason: new InvalidRequestReason({
      message: "Local attachment validation failed",
      parameter: `attachment.${category}`,
    }),
  })

export const pdfFile = Effect.fn("PDF.file")(function* (part: MediaPart) {
  const media = yield* validateMedia("PDF", part, pdfMimes).pipe(Effect.mapError(() => invalidAttachment("encoding")))
  const name = part.filename
    ?.replaceAll("\\", "/")
    .split("/")
    .at(-1)
    ?.replace(/[\u0000-\u001f\u007f]/g, "")
  return { filename: name?.trim() || "document.pdf", file_data: media.dataUrl }
})

/** Length preflight runs across selected history before any media is decoded. */
export const checkPDFBudget = Effect.fn("PDF.budget")(function* (
  request: LLMRequest,
  limits = { decoded: 20 * 1024 * 1024, encoded: 28 * 1024 * 1024 },
) {
  if (!hasPDF(request)) return
  const parts = request.messages.flatMap((message) =>
    message.role === "user" ? message.content.filter((part) => part.type === "media") : [],
  )
  let decoded = 0
  let encoded = 0
  for (const part of parts) {
    const mime = part.mediaType.toLowerCase()
    if (!userMimes.has(mime)) return yield* invalidAttachment("mime")
    if (typeof part.data !== "string") {
      decoded += part.data.byteLength
      encoded += 4 * Math.ceil(part.data.byteLength / 3)
    } else {
      if (/^(?:blob:|file:|https?:)/i.test(part.data)) return yield* invalidAttachment("source")
      const offset = part.data.startsWith("data:") ? part.data.indexOf(",") + 1 : 0
      if (part.data.startsWith("data:")) {
        if (!offset || !part.data.slice(0, offset).endsWith(";base64,")) return yield* invalidAttachment("encoding")
        if (part.data.slice(5, offset - 8).toLowerCase() !== mime) return yield* invalidAttachment("mime")
      }
      const size = part.data.length - offset
      if (!size || size % 4 !== 0) return yield* invalidAttachment("encoding")
      encoded += size
      decoded += (size / 4) * 3 - (part.data.endsWith("==") ? 2 : part.data.endsWith("=") ? 1 : 0)
    }
    if (decoded > limits.decoded || encoded > limits.encoded) return yield* invalidAttachment("budget")
  }
  for (const part of parts) {
    yield* validateMedia("PDF request", part, userMimes).pipe(Effect.mapError(() => invalidAttachment("encoding")))
  }
})

/** The actual overlaid JSON, not characters, headers, or compressed wire bytes. */
export const checkPDFBody = (request: LLMRequest, body: string) => {
  const protocol = request.model.route.protocol
  if (protocol !== "openai-chat" && protocol !== "openai-responses") return Effect.void
  return hasPDF(request) && Buffer.byteLength(body, "utf8") > 32 * 1024 * 1024
    ? Effect.fail(invalidAttachment("budget"))
    : Effect.void
}
