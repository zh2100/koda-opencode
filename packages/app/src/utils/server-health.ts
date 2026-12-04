import { usePlatform } from "@/context/platform"
import { ServerConnection } from "@/context/server"
import { createGeneratedApiForServer, createSdkForServer } from "./server"
import { ClientError } from "../../../client/src/generated/client-error"
import { Accessor, createEffect, onCleanup } from "solid-js"
import { createStore, reconcile } from "solid-js/store"

export type RelayGates = {
  relayCoreUi: boolean
  relayLayout: boolean
  relaySkills: boolean
  relayMcp: boolean
  scheduledTasks: boolean
}

export type ServerHealth = { healthy: boolean; version?: string; gates?: RelayGates }

export type PolledHealth = ServerHealth & { offlineRelayLayout?: true }

// Remember only presentation for this connection. Service capabilities still come from the current response.
export function trackServerLayout() {
  let relayLayout = false
  return (health: ServerHealth): PolledHealth => {
    if (health.gates || health.healthy) relayLayout = health.gates?.relayLayout === true
    if (!health.healthy && !health.gates && relayLayout) return { ...health, offlineRelayLayout: true }
    return health
  }
}

interface CheckServerHealthOptions {
  timeoutMs?: number
  signal?: AbortSignal
  retryCount?: number
  retryDelayMs?: number
}

const defaultTimeoutMs = 30_000
const defaultRetryCount = 2
const defaultRetryDelayMs = 100
const cacheMs = 750
const healthCache = new Map<
  string,
  { at: number; done: boolean; fetch: typeof globalThis.fetch; promise: Promise<ServerHealth> }
>()

function cacheKey(server: ServerConnection.HttpBase) {
  return `${server.url}\n${server.username ?? ""}\n${server.password ?? ""}`
}

function timeoutSignal(timeoutMs: number) {
  const timeout = (AbortSignal as unknown as { timeout?: (ms: number) => AbortSignal }).timeout
  if (timeout) {
    try {
      return {
        signal: timeout.call(AbortSignal, timeoutMs),
        clear: undefined as (() => void) | undefined,
      }
    } catch {}
  }
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), timeoutMs)
  return { signal: controller.signal, clear: () => clearTimeout(timer) }
}

function wait(ms: number, signal?: AbortSignal) {
  return new Promise<void>((resolve, reject) => {
    if (signal?.aborted) {
      reject(new DOMException("Aborted", "AbortError"))
      return
    }
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", onAbort)
      resolve()
    }, ms)
    const onAbort = () => {
      clearTimeout(timer)
      reject(new DOMException("Aborted", "AbortError"))
    }
    signal?.addEventListener("abort", onAbort, { once: true })
  })
}

function retryable(error: unknown, signal?: AbortSignal) {
  if (signal?.aborted) return false
  if (error instanceof ClientError) return error.reason === "Transport"
  if (!(error instanceof Error)) return false
  if (error.name === "AbortError" || error.name === "TimeoutError") return false
  if (error instanceof TypeError) return true
  return /network|fetch|econnreset|econnrefused|enotfound|timedout/i.test(error.message)
}

export async function checkServerHealth(
  server: ServerConnection.HttpBase,
  fetch: typeof globalThis.fetch,
  opts?: CheckServerHealthOptions,
): Promise<ServerHealth> {
  const timeout = opts?.signal ? undefined : timeoutSignal(opts?.timeoutMs ?? defaultTimeoutMs)
  const signal = opts?.signal ?? timeout?.signal
  const retryCount = opts?.retryCount ?? defaultRetryCount
  const retryDelayMs = opts?.retryDelayMs ?? defaultRetryDelayMs
  const next = (count: number, error: unknown) => {
    if (count >= retryCount || !retryable(error, signal)) return Promise.resolve({ healthy: false } as const)
    return wait(retryDelayMs * (count + 1), signal)
      .then(() => attempt(count + 1))
      .catch(() => ({ healthy: false }))
  }
  const attempt = async (count: number): Promise<ServerHealth> => {
    const current = await createGeneratedApiForServer({ server, fetch })
      .health.get({ signal })
      .then((x) => {
        const health = x as { healthy?: unknown; version?: unknown; gates?: RelayGates }
        if (typeof health.healthy !== "boolean") return { error: new Error("Invalid health response") }
        return {
          data: {
            healthy: health.healthy,
            ...(typeof health.version === "string" ? { version: health.version } : {}),
            ...(health.gates ? { gates: health.gates } : {}),
          },
        }
      })
      .catch((error) => ({ error }))
    if ("data" in current && current.data) return current.data
    if (signal?.aborted) return { healthy: false }

    return createSdkForServer({ server, fetch, signal })
      .global.health()
      .then((x) => {
        if (x.error) return next(count, x.error)
        const data = x.data as { healthy?: boolean; version?: string; gates?: RelayGates } | undefined
        return {
          healthy: data?.healthy === true,
          version: data?.version,
          gates: data?.gates,
        }
      })
      .catch((error) => next(count, error))
  }
  return attempt(0).finally(() => timeout?.clear?.())
}

const pollMs = 10_000

export function useCheckServerHealth() {
  const platform = usePlatform()
  const fetcher = platform.fetch ?? globalThis.fetch

  return (http: ServerConnection.HttpBase) => {
    const key = cacheKey(http)
    const hit = healthCache.get(key)
    const now = Date.now()
    if (hit && hit.fetch === fetcher && (!hit.done || now - hit.at < cacheMs)) return hit.promise
    const promise = checkServerHealth(http, fetcher).finally(() => {
      const next = healthCache.get(key)
      if (!next || next.promise !== promise) return
      next.done = true
      next.at = Date.now()
    })
    healthCache.set(key, { at: now, done: false, fetch: fetcher, promise })
    return promise
  }
}

export const useServerHealth = (servers: Accessor<ServerConnection.Any[]>, enabled: Accessor<boolean>) => {
  const checkServerHealth = useCheckServerHealth()
  const [status, setStatus] = createStore({} as Record<ServerConnection.Key, PolledHealth | undefined>)

  createEffect(() => {
    if (!enabled()) {
      setStatus(reconcile({}))
      return
    }
    const list = servers().map((conn) => ({ conn, track: trackServerLayout() }))
    let dead = false

    const refresh = async () => {
      const results: Record<string, PolledHealth> = {}
      await Promise.all(
        list.map(async (entry) => {
          const key = ServerConnection.key(entry.conn)
          const result = entry.track(await checkServerHealth(entry.conn.http))
          results[key] = result
          if (!dead) setStatus(key, reconcile(result))
        }),
      )
      if (dead) return
      setStatus(reconcile(results))
    }

    void refresh()
    const id = setInterval(() => void refresh(), pollMs)
    onCleanup(() => {
      dead = true
      clearInterval(id)
    })
  })

  return status
}
