// Step.Failed stores a human-readable message, including for older clients. Only
// these fixed summaries and an observed HTTP error status cross that boundary.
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
