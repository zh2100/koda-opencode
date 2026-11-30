// Historical IDs and URLs can still occur in local caches, credentials and project config.
export const providers = ["opencode", "opencode-go"]
export const provider = (id: string) => providers.includes(id)

export function hosted(value: string) {
  const host = URL.parse(value)?.hostname.replace(/\.$/, "")
  return !!host && /(^|\.)(opencode\.ai|opncd\.ai)$/.test(host)
}

export * as OpenCodeCloud from "./opencode-cloud"
