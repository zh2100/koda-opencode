import { describe, expect } from "bun:test"
import { Buffer } from "node:buffer"
import { Effect } from "effect"
import { LLM, Message, type MediaPart } from "../src"
import { OpenAIChat, OpenAIResponses } from "../src/protocols"
import { LLMClient } from "../src/route"
import { checkPDFBudget } from "../src/protocols/utils/pdf"
import { dynamicResponse } from "./lib/http"
import { it } from "./lib/effect"
import { deltaChunk } from "./lib/openai-chunks"
import { sseEvents } from "./lib/sse"

const pdf = (data: MediaPart["data"] = "JVBERi0xLjc=", filename = "report.pdf"): MediaPart => ({
  type: "media",
  mediaType: "application/pdf",
  data,
  filename,
})
const image = (size: number): MediaPart => ({ type: "media", mediaType: "image/png", data: new Uint8Array(size) })

for (const protocol of [OpenAIChat, OpenAIResponses]) {
  describe(`${protocol.route.id} native PDF`, () => {
    const model = protocol.route.with({ endpoint: { baseURL: "https://pdf.invalid/v1" } }).model({ id: "pdf-model" })
    it.effect("preserves user and historical PDF bytes, filename, and ordering", () =>
      Effect.gen(function* () {
        const prepared = yield* LLMClient.prepare(
          LLM.request({
            model,
            messages: [
              Message.user([Message.text("first"), pdf(undefined, "C:\\private\\report.pdf")]),
              Message.assistant("read"),
              Message.user([pdf(), Message.text("compare")]),
            ],
          }),
        )
        const body = JSON.stringify(prepared.body)
        expect(body).toContain(protocol === OpenAIChat ? '"type":"file"' : '"type":"input_file"')
        expect(body.match(/JVBERi0xLjc=/g)).toHaveLength(2)
        expect(body).toContain('"filename":"report.pdf"')
        expect(body).not.toContain("private")
        expect(body).not.toContain('"image_url"')
        expect(body).not.toContain('"input_image"')
        expect(prepared.body).toMatchObject(
          protocol === OpenAIChat
            ? {
                messages: [
                  {
                    role: "user",
                    content: [
                      { type: "text", text: "first" },
                      {
                        type: "file",
                        file: { filename: "report.pdf", file_data: "data:application/pdf;base64,JVBERi0xLjc=" },
                      },
                    ],
                  },
                  { role: "assistant" },
                  { role: "user" },
                ],
              }
            : {
                input: [
                  {
                    role: "user",
                    content: [
                      { type: "input_text", text: "first" },
                      {
                        type: "input_file",
                        filename: "report.pdf",
                        file_data: "data:application/pdf;base64,JVBERi0xLjc=",
                      },
                    ],
                  },
                  { role: "assistant" },
                  { role: "user" },
                ],
              },
        )
        expect(Buffer.from("JVBERi0xLjc=", "base64")).toEqual(Buffer.from("%PDF-1.7"))
        expect(body.indexOf("first")).toBeLessThan(body.indexOf("JVBERi0xLjc="))
      }),
    )

    for (const data of [
      "",
      new Uint8Array(),
      "blob:private",
      "https://private.invalid/file",
      "file:///private/report.pdf",
      "JVBERi0xLjd=",
      "data:image/png;base64,AAAA",
      "data:application/pdf,AAAA",
      "%%%%",
    ]) {
      it.effect(
        `rejects invalid attachment ${typeof data === "string" ? data.split(":")[0] || "empty" : "empty bytes"} before transport`,
        () =>
          Effect.gen(function* () {
            let calls = 0
            const error = yield* LLMClient.generate(LLM.request({ model, messages: [Message.user(pdf(data))] })).pipe(
              Effect.provide(
                dynamicResponse((input) =>
                  Effect.sync(() => {
                    calls++
                    return input.respond("")
                  }),
                ),
              ),
              Effect.flip,
            )
            expect(error.reason).toMatchObject({ _tag: "InvalidRequest" })
            expect(JSON.stringify(error)).not.toContain("private")
            expect(calls).toBe(0)
          }),
      )
    }

    it.effect("enforces cumulative history PDF + current image decoded boundary and +1", () =>
      Effect.gen(function* () {
        const request = (extra: number) =>
          LLM.request({
            model,
            messages: [
              Message.user(pdf(new Uint8Array(10 * 1024 * 1024))),
              Message.assistant("history"),
              Message.user(image(10 * 1024 * 1024 + extra)),
            ],
          })
        yield* LLMClient.prepare(request(0))
        const error = yield* LLMClient.prepare(request(1)).pipe(Effect.flip)
        expect(error.reason).toMatchObject({ _tag: "InvalidRequest", parameter: "attachment.budget" })
      }),
    )

    it.effect("counts repeated attachments and base64 padding independently", () =>
      Effect.gen(function* () {
        const part = pdf("AA==")
        const request = LLM.request({ model, messages: [Message.user([part, part, part])] })
        yield* checkPDFBudget(request, { decoded: 3, encoded: 12 })
        const error = yield* checkPDFBudget(request, { decoded: 3, encoded: 11 }).pipe(Effect.flip)
        expect(error.reason).toMatchObject({ parameter: "attachment.budget" })
      }),
    )

    it.effect("checks final overlaid serialized UTF-8 JSON at 32 MiB and +1 before transport", () =>
      Effect.gen(function* () {
        const base = LLM.request({ model, messages: [Message.user(pdf())] })
        const prepared = yield* LLMClient.prepare<Record<string, unknown>>(base)
        const remaining =
          32 * 1024 * 1024 - Buffer.byteLength(JSON.stringify({ ...prepared.body, padding: "" }), "utf8")
        const padding = "中".repeat(Math.floor(remaining / 3)) + "x".repeat(remaining % 3)
        yield* LLMClient.prepare(LLM.request({ ...base, http: { body: { padding } } }))
        expect(Buffer.byteLength(JSON.stringify({ ...prepared.body, padding }), "utf8")).toBe(32 * 1024 * 1024)
        let calls = 0
        const error = yield* LLMClient.generate(
          LLM.request({ ...base, http: { body: { padding: padding + "x" } } }),
        ).pipe(
          Effect.provide(
            dynamicResponse((input) =>
              Effect.sync(() => {
                calls++
                return input.respond("")
              }),
            ),
          ),
          Effect.flip,
        )
        expect(error.reason).toMatchObject({ parameter: "attachment.budget" })
        expect(calls).toBe(0)
        yield* LLMClient.prepare(
          LLM.request({ model, prompt: "no PDF", http: { body: { padding: padding + "x".repeat(1024) } } }),
        )
      }),
    )

    it.effect("uses one synthetic transport for a valid PDF without Files API requests", () =>
      Effect.gen(function* () {
        let calls = 0
        const result = yield* LLMClient.generate(LLM.request({ model, messages: [Message.user(pdf())] })).pipe(
          Effect.provide(
            dynamicResponse((input) =>
              Effect.sync(() => {
                calls++
                expect(input.text).toContain("JVBERi0xLjc=")
                return input.respond(
                  protocol === OpenAIChat
                    ? sseEvents(deltaChunk({ role: "assistant", content: "PDF accepted" }), deltaChunk({}, "stop"))
                    : sseEvents(
                        { type: "response.output_text.delta", item_id: "msg_pdf", delta: "PDF accepted" },
                        { type: "response.completed", response: { id: "resp_pdf" } },
                      ),
                  { headers: { "content-type": "text/event-stream" } },
                )
              }),
            ),
          ),
        )
        expect(calls).toBe(1)
        expect(result.text).toBe("PDF accepted")
      }),
    )
  })
}
