import { execFile } from "node:child_process"
import { join } from "node:path"
import { promisify } from "node:util"
import { Effect, Option } from "effect"
import { FetchHttpClient, HttpClient, HttpClientError } from "effect/unstable/http"
import { shouldProxy } from "../util/proxy-env"

const run = promisify(execFile)
const resolveProxy = [
  "$ErrorActionPreference = 'Stop'",
  "$target = [uri]$env:OPENCODE_PROXY_ORIGIN",
  "$proxy = [System.Net.WebRequest]::GetSystemWebProxy().GetProxy($target)",
  "if ($proxy -and $proxy -ne $target) { $proxy.AbsoluteUri }",
].join("\n")

async function systemProxy(origin: string) {
  const root = process.env.SystemRoot
  if (!root) throw new Error("Missing Windows system directory")
  const result = await run(
    join(root, "System32", "WindowsPowerShell", "v1.0", "powershell.exe"),
    ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", resolveProxy],
    { env: { ...process.env, OPENCODE_PROXY_ORIGIN: origin }, windowsHide: true, timeout: 10000, maxBuffer: 8192 },
  )
  const value = result.stdout.trim()
  if (!value) return
  const url = new URL(value)
  if (url.protocol !== "http:" && url.protocol !== "https:") throw new Error("Unsupported system proxy protocol")
  return url.href
}

export function windowsProviderClient(client: HttpClient.HttpClient, resolve = systemProxy, env = process.env) {
  // Share simultaneous lookups and refresh the route when the Windows proxy or VPN changes.
  let last: { origin: string; expires: number; result: Promise<string | undefined> } | undefined
  return HttpClient.transform(client, (response, request) =>
    Effect.gen(function* () {
      const url = URL.parse(request.url)
      if (
        url?.protocol !== "https:" ||
        env.HTTPS_PROXY ||
        env.HTTP_PROXY ||
        env.ALL_PROXY ||
        !shouldProxy(url.hostname.toLowerCase(), Number(url.port || 443), env.NO_PROXY ?? "")
      )
        return yield* response
      const init = Option.getOrUndefined(yield* Effect.serviceOption(FetchHttpClient.RequestInit))
      if (init && "proxy" in init && init.proxy !== undefined) return yield* response
      const now = Date.now()
      if (last?.origin !== url.origin || last.expires <= now) {
        last = { origin: url.origin, expires: now + 60_000, result: resolve(url.origin) }
      }
      const lookup = last
      const proxy = yield* Effect.tryPromise({
        try: () => lookup.result,
        catch: (cause) => {
          if (last === lookup) last = undefined
          return new HttpClientError.HttpClientError({ reason: new HttpClientError.TransportError({ request, cause }) })
        },
      })
      if (!proxy) return yield* response
      const options = { ...init, proxy }
      return yield* response.pipe(Effect.provideService(FetchHttpClient.RequestInit, options))
    }),
  )
}
