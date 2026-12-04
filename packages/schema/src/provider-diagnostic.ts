export * as ProviderDiagnostic from "./provider-diagnostic"

import { Schema } from "effect"

// Step.Failed keeps fixed summaries for older clients. ProviderFailed carries
// separately allowlisted evidence, never provider messages, bodies, or headers.
export const messages = {
  prepare: "Could not prepare the provider request",
  rejected: "Provider rejected the request",
  missing: "Provider endpoint or resource not found",
  authentication: "Provider authentication failed",
  limit: "Provider rate limit reached",
  quota: "Provider quota exceeded",
  policy: "Request blocked by provider policy",
  server: "Provider returned a server error",
  http: "Provider returned an HTTP error",
  stream: "Provider reported an error in the response stream",
  streamLimit: "Provider reported a rate limit in the response stream",
  streamQuota: "Provider reported insufficient quota in the response stream",
  streamPolicy: "Provider reported a policy restriction in the response stream",
  decode: "Provider returned an invalid response",
  transport: "Provider transport failed",
  route: "No matching provider route was available",
} as const

export type Category = keyof typeof messages

export const Code = Schema.Literals([
  "context_length_exceeded",
  "model_context_window_exceeded",
  "insufficient_quota",
  "rate_limit_exceeded",
  "content_filter",
  "content_policy_violation",
  "invalid_api_key",
  "invalid_request_error",
  "server_error",
])
export type Code = typeof Code.Type

export const Protocol = Schema.Literals([
  "openai-chat",
  "openai-compatible-chat",
  "openai-responses",
  "anthropic-messages",
  "gemini",
  "bedrock-converse",
])

export const Failure = Schema.Struct({
  purpose: Schema.Literals(["task", "compaction"]),
  // Generated locally per provider turn, not copied from provider-controlled headers.
  requestID: Schema.String.check(Schema.isUUID()),
  protocol: Schema.optional(Protocol),
  category: Schema.Literals([
    ...Object.keys(messages).filter((key): key is Category => Object.hasOwn(messages, key)),
    "unknown",
  ]),
  code: Schema.optional(Code),
  classification: Schema.optional(Schema.Literal("context-overflow")),
  status: Schema.optional(Schema.Int.check(Schema.isGreaterThanOrEqualTo(400), Schema.isLessThanOrEqualTo(599))),
}).annotate({ identifier: "ProviderDiagnostic.Failure" })
export type Failure = typeof Failure.Type

export function code(value: unknown) {
  return Schema.is(Code)(value) ? value : undefined
}

export function streamFailure(codes: readonly unknown[]) {
  if (codes.includes("insufficient_quota")) return "streamQuota"
  if (codes.includes("rate_limit_exceeded")) return "streamLimit"
  if (codes.includes("content_filter") || codes.includes("content_policy_violation")) return "streamPolicy"
  return "stream"
}

export function format(category: Category, status?: number) {
  return status !== undefined && Number.isInteger(status) && status >= 400 && status <= 599
    ? `${messages[category]} (HTTP ${status})`
    : messages[category]
}

// Match complete summaries only; legacy and unrelated errors render unchanged.
const categories = new Map<string, Category>(
  Object.keys(messages)
    .filter((key): key is Category => Object.hasOwn(messages, key))
    .map((key) => [messages[key], key]),
)

export function parse(message: string) {
  const status = / \(HTTP ([45]\d{2})\)$/.exec(message)
  const category = categories.get(status ? message.slice(0, status.index) : message)
  if (category) return { category, status: status?.[1] }
}
