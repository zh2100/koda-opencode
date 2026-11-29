import { describe, expect, test } from "bun:test"
import type { OpenCodeEvent } from "@opencode-ai/client"
import type { SessionMessageInfo } from "@/utils/protocol-types"
import { adaptV2SessionEvent, createV2SessionReducer } from "./server-session-v2-reducer"

const event = (input: object) => input as OpenCodeEvent
const base = { created: 1, location: { directory: "/repo" }, durable: { aggregateID: "ses_1", seq: 1, version: 1 } }

describe("v2 session reducer", () => {
  test("replays a safe request failure once without manufacturing an assistant or model", () => {
    const reducer = createV2SessionReducer()
    const normalized = adaptV2SessionEvent(
      event({
        ...base,
        id: "evt_failure",
        type: "session.next.request.failed",
        data: {
          sessionID: "ses_1",
          timestamp: 2,
          messageID: "msg_failure",
          userMessageID: "msg_user",
          category: "startup-timeout",
        },
      }),
    )
    if (!normalized) throw new Error("Request failure not recognized")
    const first = reducer.reduce([], normalized)
    if (!first) throw new Error("Request failure not projected")
    expect(first.messages).toHaveLength(1)
    expect(first.messages[0]).toMatchObject({
      type: "request-failed",
      id: "msg_failure",
      userMessageID: "msg_user",
      category: "startup-timeout",
    })
    expect(first.messages[0]).not.toHaveProperty("model")
    expect(first.messages[0]).not.toHaveProperty("agent")
    expect(reducer.reduce(first.messages, normalized)?.messages ?? first.messages).toEqual(first.messages)
  })

  test("merges replayed image results by stable message ID and retains durable order", () => {
    const reducer = createV2SessionReducer()
    const message = {
      type: "image-edit-result" as const,
      id: "msg_image",
      sessionID: "ses_1",
      editID: crypto.randomUUID(),
      prompt: "edit",
      source: { type: "upload" as const, digest: "0".repeat(64) },
      time: { created: 1 },
    }
    const normalized = adaptV2SessionEvent(
      event({
        ...base,
        id: "evt_image",
        type: "session.next.image.edit.result",
        data: { sessionID: "ses_1", timestamp: 1, message },
      }),
    )
    if (!normalized) throw new Error("Image event not recognized")
    const first = reducer.reduce([], normalized)
    if (!first) throw new Error("Image event not projected")
    expect(first.messages).toEqual([{ ...message, seq: 1 }])
    expect(reducer.reduce(first.messages, normalized)?.messages ?? first.messages).toEqual(first.messages)
  })
  test("projects promoted input and streaming assistant content", () => {
    const reducer = createV2SessionReducer()
    let messages: SessionMessageInfo[] = []
    const apply = (input: object) => {
      const result = reducer.reduce(messages, adaptV2SessionEvent(event(input))!)
      if (result) messages = result.messages
      return result
    }

    apply({
      ...base,
      id: "evt_admitted",
      type: "session.input.admitted",
      data: {
        sessionID: "ses_1",
        inputID: "msg_user",
        input: { type: "user", delivery: "steer", data: { text: "hello" } },
      },
    })
    apply({
      ...base,
      id: "evt_promoted",
      type: "session.input.promoted",
      data: { sessionID: "ses_1", inputID: "msg_user" },
    })
    apply({
      ...base,
      id: "evt_step",
      type: "session.step.started",
      data: {
        sessionID: "ses_1",
        assistantMessageID: "msg_assistant",
        agent: "build",
        model: { id: "model", providerID: "provider" },
      },
    })
    apply({
      ...base,
      id: "evt_text_start",
      type: "session.next.text.started",
      data: { sessionID: "ses_1", assistantMessageID: "msg_assistant", textID: "text_1" },
    })
    apply({
      ...base,
      id: "evt_text_delta",
      type: "session.next.text.delta",
      data: { sessionID: "ses_1", assistantMessageID: "msg_assistant", textID: "text_1", delta: "hel" },
    })
    apply({
      ...base,
      id: "evt_text_end",
      type: "session.next.text.ended",
      data: { sessionID: "ses_1", assistantMessageID: "msg_assistant", textID: "text_1", text: "hello" },
    })

    expect(messages[0]).toMatchObject({ id: "msg_user", type: "user", text: "hello" })
    expect(messages[1]).toMatchObject({
      id: "msg_assistant",
      type: "assistant",
      content: [{ type: "text", text: "hello" }],
    })
  })

  test("folds tool, retry, and completion events", () => {
    const reducer = createV2SessionReducer()
    let messages: SessionMessageInfo[] = []
    const apply = (input: object) => {
      const result = reducer.reduce(messages, adaptV2SessionEvent(event(input))!)
      if (result) messages = result.messages
    }

    apply({
      ...base,
      id: "evt_step",
      type: "session.step.started",
      data: {
        sessionID: "ses_1",
        assistantMessageID: "msg_assistant",
        agent: "build",
        model: { id: "model", providerID: "provider" },
      },
    })
    apply({
      ...base,
      id: "evt_tool_start",
      type: "session.tool.input.started",
      data: { sessionID: "ses_1", assistantMessageID: "msg_assistant", callID: "call_1", name: "bash" },
    })
    apply({
      ...base,
      id: "evt_tool_delta",
      type: "session.tool.input.delta",
      data: { sessionID: "ses_1", assistantMessageID: "msg_assistant", callID: "call_1", delta: "{}" },
    })
    apply({
      ...base,
      id: "evt_tool_called",
      type: "session.tool.called",
      data: { sessionID: "ses_1", assistantMessageID: "msg_assistant", callID: "call_1", input: {}, executed: true },
    })
    apply({
      ...base,
      id: "evt_tool_success",
      type: "session.tool.success",
      data: {
        sessionID: "ses_1",
        assistantMessageID: "msg_assistant",
        callID: "call_1",
        metadata: {},
        content: [{ type: "text", text: "done" }],
        executed: true,
      },
    })
    apply({
      ...base,
      id: "evt_retry",
      type: "session.retry.scheduled",
      data: {
        sessionID: "ses_1",
        assistantMessageID: "msg_assistant",
        attempt: 2,
        at: 10,
        error: { type: "ProviderError", message: "retry" },
      },
    })
    apply({ ...base, id: "evt_done", type: "session.execution.succeeded", data: { sessionID: "ses_1" } })

    expect(messages[0]).toMatchObject({
      type: "assistant",
      retry: undefined,
      content: [{ type: "tool", id: "call_1", state: { status: "completed", content: [{ text: "done" }] } }],
    })
  })

  test("requests hydration when promotion admission was missed", () => {
    const result = createV2SessionReducer().reduce(
      [],
      adaptV2SessionEvent(
        event({
          ...base,
          id: "evt_promoted",
          type: "session.input.promoted",
          data: { sessionID: "ses_1", inputID: "msg_user" },
        }),
      )!,
    )

    expect(result).toMatchObject({ sessionID: "ses_1", missing: "msg_user", touched: [] })
  })

  test("folds reasoning deltas by reasoning ID without duplicating content", () => {
    const reducer = createV2SessionReducer()
    let messages: SessionMessageInfo[] = []
    const apply = (input: object) => {
      const result = reducer.reduce(messages, adaptV2SessionEvent(event(input))!)
      if (result) messages = result.messages
    }

    apply({
      ...base,
      id: "evt_step_reasoning",
      type: "session.step.started",
      data: {
        sessionID: "ses_1",
        assistantMessageID: "msg_reasoning",
        agent: "build",
        model: { id: "model", providerID: "provider" },
      },
    })
    apply({
      ...base,
      id: "evt_reasoning_start",
      type: "session.next.reasoning.started",
      data: { sessionID: "ses_1", assistantMessageID: "msg_reasoning", reasoningID: "reasoning_1" },
    })
    apply({
      ...base,
      id: "evt_reasoning_delta_1",
      type: "session.next.reasoning.delta",
      data: { sessionID: "ses_1", assistantMessageID: "msg_reasoning", reasoningID: "reasoning_1", delta: "我" },
    })
    apply({
      ...base,
      id: "evt_reasoning_delta_2",
      type: "session.next.reasoning.delta",
      data: { sessionID: "ses_1", assistantMessageID: "msg_reasoning", reasoningID: "reasoning_1", delta: "看看" },
    })
    apply({
      ...base,
      id: "evt_reasoning_end",
      type: "session.next.reasoning.ended",
      data: { sessionID: "ses_1", assistantMessageID: "msg_reasoning", reasoningID: "reasoning_1", text: "我看看" },
    })

    expect(messages).toHaveLength(1)
    expect(messages[0]).toMatchObject({
      type: "assistant",
      content: [{ type: "reasoning", id: "reasoning_1", text: "我看看" }],
    })
  })
})
