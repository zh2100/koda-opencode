import { describe, expect, test } from "bun:test"
import { LLMEvent } from "@opencode-ai/llm"
import { imageResponseFrame } from "../src/session/runner/image-intent"

describe("imageResponseFrame text compatibility", () => {
  for (const value of [
    "Hello!",
    "你好！",
    "\n  Hello!",
    "[link](https://example.test)",
    "[textual]",
    "```\n[new]\n```",
    "[ne",
    "[text] literal",
    "Hello!\n[new]",
  ]) {
    for (const chunks of [[value], Array.from(value)]) {
      test(`preserves ${JSON.stringify(value)} in ${chunks.length} chunks`, () => {
        const frame = imageResponseFrame()
        const output = [
          LLMEvent.textStart({ id: "a" }),
          ...chunks.map((text) => LLMEvent.textDelta({ id: "a", text })),
          LLMEvent.textEnd({ id: "a" }),
          LLMEvent.stepFinish({ index: 0, reason: "stop" }),
          LLMEvent.finish({ reason: "stop" }),
        ].flatMap((event) => frame.read(event))
        expect(
          output
            .filter((event) => event.type === "text-delta")
            .map((event) => event.text)
            .join(""),
        ).toBe(value)
        expect(output.filter((event) => event.type === "text-start")).toHaveLength(1)
        expect(output.filter((event) => event.type === "text-end")).toHaveLength(1)
        expect(frame.decision()).toBeUndefined()
        expect(frame.error()).toBeUndefined()
        expect(frame.incomplete()).toBe(false)
      })
    }
  }

  test("releases ordinary text before the stream ends", () => {
    const frame = imageResponseFrame()
    expect(frame.read(LLMEvent.textStart({ id: "a" }))).toEqual([])
    expect(frame.read(LLMEvent.textDelta({ id: "a", text: "Hello" }))).toEqual([
      LLMEvent.textStart({ id: "a" }),
      LLMEvent.textDelta({ id: "a", text: "Hello" }),
    ])
    expect(frame.read(LLMEvent.textDelta({ id: "a", text: "\n[new]" }))).toEqual([
      LLMEvent.textDelta({ id: "a", text: "\n[new]" }),
    ])
    expect(frame.decision()).toBeUndefined()
  })

  for (const chunks of [["[text]\r\nHello!"], ["[te", "xt]\r", "\nHello!"]])
    test(`strips a legacy header in ${chunks.length} chunks`, () => {
      const frame = imageResponseFrame()
      frame.read(LLMEvent.textStart({ id: "a" }))
      const output = chunks.flatMap((text) => frame.read(LLMEvent.textDelta({ id: "a", text })))
      expect(
        output
          .filter((event) => event.type === "text-delta")
          .map((event) => event.text)
          .join(""),
      ).toBe("Hello!")
    })

  for (const chunks of [["[new]\nDone!"], ["[new]\n", "Done!"]])
    test(`rejects a decision with extra content in ${chunks.length} chunks`, () => {
      const frame = imageResponseFrame()
      frame.read(LLMEvent.textStart({ id: "a" }))
      expect(chunks.flatMap((text) => frame.read(LLMEvent.textDelta({ id: "a", text })))).toEqual([])
      expect(frame.error()).toBe("Invalid response framing. No image request was sent.")
      expect(frame.decision()).toBeUndefined()
    })

  test("does not label a local validation failure as a provider error", () => {
    const frame = imageResponseFrame(true)
    frame.read(LLMEvent.textStart({ id: "a" }))
    expect(frame.read(LLMEvent.textDelta({ id: "a", text: "Done, your image is attached." }))).toEqual([])
    expect(frame.error()).toBeDefined()
  })

  test("keeps an unterminated decision incomplete", () => {
    const frame = imageResponseFrame()
    frame.read(LLMEvent.textStart({ id: "a" }))
    frame.read(LLMEvent.textDelta({ id: "a", text: "[new]\n" }))
    expect(frame.incomplete()).toBe(true)
  })
})
