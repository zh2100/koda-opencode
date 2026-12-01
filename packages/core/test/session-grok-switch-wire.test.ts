import { expect, test } from "bun:test"
import { LLM, LLMClient } from "@opencode-ai/llm"
import { RequestExecutor } from "@opencode-ai/llm/route"
import { ModelV2 } from "@opencode-ai/core/model"
import { ProviderV2 } from "@opencode-ai/core/provider"
import { SessionMessage } from "@opencode-ai/core/session/message"
import { SessionRunnerModel } from "@opencode-ai/core/session/runner/model"
import { toLLMMessages } from "@opencode-ai/core/session/runner/to-llm-message"
import { DateTime, Effect, Layer } from "effect"

const created = DateTime.makeUnsafe(0)
const runtime = LLMClient.layer.pipe(Layer.provide(RequestExecutor.fetchLayer))

for (const reasoning of [false, true]) {
  for (const effort of [undefined, "high", "xhigh"]) {
    test(`GPT text history to grok-4.7: reasoning=${reasoning}, effort=${effort ?? "default"}`, async () => {
      const sent: unknown[] = []
      const server = Bun.serve({
        hostname: "127.0.0.1",
        port: 0,
        async fetch(request) {
          expect(new URL(request.url).pathname).toBe("/v1/chat/completions")
          expect(request.headers.get("authorization")).toBe("Bearer synthetic-key")
          sent.push(await request.json())
          return new Response(
            `data: ${JSON.stringify({ choices: [{ delta: { content: "OK" }, finish_reason: "stop" }] })}\n\ndata: [DONE]\n\n`,
            { headers: { "content-type": "text/event-stream" } },
          )
        },
      })
      try {
        const model = await Effect.runPromise(
          SessionRunnerModel.fromCatalogModel(
            ModelV2.Info.make({
              id: ModelV2.ID.make("grok-4.7"),
              providerID: ProviderV2.ID.make("synthetic-relay"),
              name: "Grok fixture",
              api: {
                id: ModelV2.ID.make("grok-4.7"),
                type: "aisdk",
                package: "@ai-sdk/openai-compatible",
                url: `http://127.0.0.1:${server.port}/v1`,
              },
              capabilities: { tools: true, input: ["text"], output: ["text"] },
              request: { headers: {}, body: effort ? { reasoning_effort: effort } : {} },
              variants: [],
              time: { released: 0 },
              cost: [],
              status: "active",
              enabled: true,
              limit: { context: 128000, output: 4096 },
            }),
            { type: "key", key: "synthetic-key" },
          ),
        )
        const history = [
          SessionMessage.User.make({
            id: SessionMessage.ID.make("msg_gpt_user"),
            type: "user",
            text: "Say hello",
            time: { created },
          }),
          SessionMessage.Assistant.make({
            id: SessionMessage.ID.make("msg_gpt_assistant"),
            type: "assistant",
            agent: "build",
            model: { id: ModelV2.ID.make("gpt-fixture"), providerID: ProviderV2.ID.make("synthetic-relay") },
            content: [
              ...(reasoning
                ? [
                    SessionMessage.AssistantReasoning.make({
                      type: "reasoning",
                      id: "rs_fixture",
                      text: "Visible GPT thought",
                      providerMetadata: {
                        openai: { itemId: "rs_private", reasoningEncryptedContent: "synthetic-encrypted-state" },
                      },
                    }),
                  ]
                : []),
              SessionMessage.AssistantText.make({ type: "text", id: "text_fixture", text: "Hello" }),
            ],
            time: { created, completed: created },
          }),
          SessionMessage.User.make({
            id: SessionMessage.ID.make("msg_grok_user"),
            type: "user",
            text: "Reply OK",
            time: { created },
          }),
        ]
        const original = structuredClone(history)
        const response = await Effect.runPromise(
          LLMClient.generate(
            LLM.request({ model, system: "Synthetic system", messages: toLLMMessages(history, model) }),
          ).pipe(Effect.provide(runtime)),
        )
        expect(response.text).toBe("OK")
        expect(sent).toHaveLength(1)
        expect(sent[0]).toMatchObject({
          model: "grok-4.7",
          messages: [
            { role: "system", content: "Synthetic system" },
            { role: "user", content: "Say hello" },
            { role: "assistant", content: reasoning ? "Visible GPT thought\nHello" : "Hello" },
            { role: "user", content: "Reply OK" },
          ],
          ...(effort ? { reasoning_effort: effort } : {}),
        })
        if (!effort) expect(sent[0]).not.toHaveProperty("reasoning_effort")
        const wire = JSON.stringify(sent)
        expect(wire).not.toContain("synthetic-encrypted-state")
        expect(wire).not.toContain("rs_private")
        expect(wire).not.toContain("reasoning_content")
        expect(wire).not.toContain("previous_response_id")
        expect(wire).not.toContain("synthetic-key")
        expect(JSON.stringify(history).includes("synthetic-encrypted-state")).toBe(reasoning)
        expect(history).toEqual(original)
      } finally {
        await server.stop(true)
      }
    })
  }
}
