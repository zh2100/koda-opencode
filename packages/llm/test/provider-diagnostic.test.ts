import { expect, test } from "bun:test"
import { Schema } from "effect"
import { ProviderDiagnostic } from "@opencode-ai/schema/provider-diagnostic"
import { SessionEvent } from "@opencode-ai/schema/session-event"
import {
  HttpContext,
  HttpRequestDetails,
  HttpResponseDetails,
  InvalidRequestReason,
  LLMError,
  LLMEvent,
  ToolErrorProjection,
} from "../src"

const input = { purpose: "task", requestID: "00000000-0000-4000-8000-000000000001", protocol: "openai-chat" } as const

test("diagnostics retain only closed fields and allowlisted stream codes", () => {
  const diagnostic = ToolErrorProjection.diagnostic(
    LLMEvent.providerError({
      message: "private-token screenshot:data:image/png;base64,PRIVATE",
      streamFailure: "stream",
      code: "context_length_exceeded",
      classification: "context-overflow",
      providerMetadata: { private: { authorization: "Bearer secret" } },
    }),
    input,
  )
  expect(diagnostic).toEqual({
    ...input,
    category: "stream",
    code: "context_length_exceeded",
    classification: "context-overflow",
    status: undefined,
  })
  expect(Schema.is(ProviderDiagnostic.Failure)(diagnostic)).toBe(true)
  expect(JSON.stringify(diagnostic)).not.toContain("private")
  expect(JSON.stringify(diagnostic)).not.toContain("secret")
})

test("diagnostics parse HTTP code without retaining body, request URL, headers or remote request ID", () => {
  const diagnostic = ToolErrorProjection.diagnostic(
    new LLMError({
      module: "private-module",
      method: "private-method",
      reason: new InvalidRequestReason({
        message: "private-message",
        http: new HttpContext({
          request: new HttpRequestDetails({
            method: "POST",
            url: "https://private-url",
            headers: { authorization: "private-key" },
          }),
          response: new HttpResponseDetails({ status: 400, headers: { "x-request-id": "private-request" } }),
          requestId: "private-request",
          body: JSON.stringify({
            error: { code: "context_length_exceeded", message: "private-body" },
            extra: "private",
          }),
        }),
      }),
    }),
    input,
  )
  expect(diagnostic).toEqual({
    ...input,
    category: "rejected",
    status: 400,
    code: "context_length_exceeded",
    classification: undefined,
  })
  expect(JSON.stringify(diagnostic)).not.toContain("private")
})

for (const body of ["not-json", '{"error":{"code":"private-token"}}', '{"error":{"code":413}}']) {
  test(`unknown or malformed HTTP code is omitted: ${body}`, () => {
    const diagnostic = ToolErrorProjection.diagnostic(
      new LLMError({
        module: "test",
        method: "test",
        reason: new InvalidRequestReason({
          message: "private",
          http: new HttpContext({
            request: new HttpRequestDetails({ method: "POST", url: "private", headers: {} }),
            body,
          }),
        }),
      }),
      { ...input, protocol: "https://private-url" },
    )
    expect(diagnostic.code).toBeUndefined()
    expect(diagnostic.protocol).toBeUndefined()
    expect(diagnostic.category).toBe("unknown")
    expect(JSON.stringify(diagnostic)).not.toContain("private")
  })
}

test("legacy step errors remain valid and provider diagnostics are durable but not transcript messages", () => {
  expect(Schema.is(SessionEvent.UnknownError)({ type: "unknown", message: "Provider request failed" })).toBe(true)
  expect(SessionEvent.ProviderFailed.type).toBe("session.next.provider.failed")
  expect(Schema.is(ProviderDiagnostic.Failure)({ ...input, category: "stream", code: "private" })).toBe(false)
  expect(Schema.is(ProviderDiagnostic.Failure)({ ...input, category: "stream", status: 200 })).toBe(false)
})
