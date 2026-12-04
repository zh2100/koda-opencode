import { expect, test } from "bun:test"
import { Effect, Option } from "effect"
import { FetchHttpClient, HttpClient, HttpClientResponse } from "effect/unstable/http"
import { windowsProviderClient } from "../src/effect/windows-provider-client"

test("desktop provider selects the Windows proxy per origin and preserves caller overrides", async () => {
  const destinations: string[] = []
  const options: unknown[] = []
  const env: NodeJS.ProcessEnv = { NO_PROXY: "localhost,.internal.test" }
  const client = windowsProviderClient(
    HttpClient.make((request) =>
      Effect.gen(function* () {
        options.push(Option.getOrUndefined(yield* Effect.serviceOption(FetchHttpClient.RequestInit)))
        return HttpClientResponse.fromWeb(request, new Response())
      }),
    ),
    async (origin) => {
      destinations.push(origin)
      if (origin === "https://direct.test") return
      return "http://proxy.test:8080/"
    },
    env,
  )
  const target = "https://relay.test/v1/chat/completions?private=query"
  const send = client.get(target).pipe(Effect.provideService(FetchHttpClient.RequestInit, { redirect: "manual" }))
  await Promise.all([Effect.runPromise(send), Effect.runPromise(send)])
  await Effect.runPromise(client.get("https://direct.test"))
  await Effect.runPromise(client.get("https://api.internal.test"))
  await Effect.runPromise(client.get("http://localhost"))
  env.HTTPS_PROXY = "http://explicit.test"
  await Effect.runPromise(client.get(target))
  delete env.HTTPS_PROXY
  const override = { redirect: "error" as const, proxy: "http://request.test" }
  await Effect.runPromise(client.get(target).pipe(Effect.provideService(FetchHttpClient.RequestInit, override)))
  expect(destinations).toEqual(["https://relay.test", "https://direct.test"])
  expect(options).toEqual([
    { redirect: "manual", proxy: "http://proxy.test:8080/" },
    { redirect: "manual", proxy: "http://proxy.test:8080/" },
    undefined,
    undefined,
    undefined,
    undefined,
    override,
  ])
})
