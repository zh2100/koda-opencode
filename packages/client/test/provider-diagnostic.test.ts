import { expect, test } from "bun:test"
import { DateTime, Effect, Stream } from "effect"
import { HttpClient, HttpClientResponse } from "effect/unstable/http"
import { OpenCode, Session } from "../src/effect"

const event = {
  id: "evt_provider_failure",
  type: "session.next.provider.failed",
  durable: { aggregateID: "ses_diagnostic", seq: 2, version: 1 },
  data: {
    sessionID: "ses_diagnostic",
    timestamp: 1_717_171_717_000,
    diagnostic: {
      purpose: "compaction",
      requestID: "00000000-0000-4000-8000-000000000001",
      protocol: "openai-chat",
      category: "streamLimit",
      code: "rate_limit_exceeded",
    },
  },
} as const

function response(url: string) {
  if (url.includes("/history")) return Response.json({ data: [event], hasMore: false })
  return new Response(`data: ${JSON.stringify(event)}\n\n`, {
    headers: { "content-type": "text/event-stream" },
  })
}

test("Promise clients retain provider diagnostics in global events, session events and history", async () => {
  const { OpenCode } = await import("../src")
  const client = OpenCode.make({
    baseUrl: "http://localhost:3000",
    fetch: async (input) => response(input instanceof Request ? input.url : String(input)),
  })
  const global = []
  for await (const item of client.events.subscribe()) global.push(item)
  const session = []
  for await (const item of client.sessions.events({ sessionID: event.data.sessionID })) session.push(item)
  expect(global).toEqual([event])
  expect(session).toEqual([event])
  expect(await client.sessions.history({ sessionID: event.data.sessionID })).toEqual({ data: [event], hasMore: false })
})

test("Effect clients decode provider diagnostics in global events, session events and history", async () => {
  const httpClient = HttpClient.make((request) =>
    Effect.succeed(HttpClientResponse.fromWeb(request, response(request.url))),
  )
  const result = await Effect.gen(function* () {
    const client = yield* OpenCode.make({ baseUrl: "http://localhost:3000" })
    const sessionID = Session.ID.make(event.data.sessionID)
    const global = yield* client.events.subscribe().pipe(Stream.runCollect)
    const session = yield* client.sessions.events({ sessionID }).pipe(Stream.runCollect)
    const history = yield* client.sessions.history({ sessionID })
    return [global[0], session[0], history.data[0]]
  }).pipe(Effect.provideService(HttpClient.HttpClient, httpClient), Effect.runPromise)
  for (const item of result) {
    expect(item?.type).toBe(event.type)
    if (item?.type !== event.type) throw new Error("Expected provider failure event")
    expect(item.data.diagnostic).toEqual(event.data.diagnostic)
    expect(DateTime.toEpochMillis(item.data.timestamp)).toBe(event.data.timestamp)
    expect(item.durable).toEqual(event.durable)
  }
})
