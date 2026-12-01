import { afterEach, beforeAll, beforeEach, expect, mock, test } from "bun:test"
import { createComponent } from "solid-js"
import { render } from "solid-js/web"

let LocalProvider: typeof import("../src/context/local").LocalProvider
let useLocal: typeof import("../src/context/local").useLocal
const params: { id?: string } = {}
const preferences = new Map<string, string>()
const agent = {
  name: "build",
  mode: "primary",
  model: { providerID: "relay", modelID: "gpt-5.2" },
  variant: "xhigh",
}
const catalog = [
  { id: "gpt-5.2", provider: { id: "relay" }, variants: { high: {}, xhigh: {} } },
  { id: "grok-4.7", provider: { id: "relay" }, variants: { low: {}, high: {}, xhigh: {} } },
  { id: "grok-4.7", provider: { id: "other" }, variants: { low: {}, high: {}, xhigh: {} } },
  { id: "plain", provider: { id: "relay" }, variants: {} },
]
const cleanups: Array<() => void> = []

beforeAll(async () => {
  mock.module("@solidjs/router", () => ({ useParams: () => params }))
  mock.module("@/context/sdk", () => ({ useSDK: () => () => ({ directory: "/synthetic-repo" }) }))
  mock.module("@/context/server-sdk", () => ({ useServerSDK: () => () => ({ scope: "synthetic" }) }))
  mock.module("@/context/sync", () => ({
    useSync: () => () => ({ data: { agent: [agent], config: {} } }),
  }))
  mock.module("@/context/settings", () => ({
    useSettings: () => ({ visibility: { customAgents: () => true } }),
  }))
  mock.module("@/hooks/use-providers", () => ({
    useProviders: () => ({
      all: () =>
        new Map(
          ["relay", "other"].map((id) => [
            id,
            {
              models: Object.fromEntries(
                catalog.filter((model) => model.provider.id === id).map((model) => [model.id, model]),
              ),
            },
          ]),
        ),
      connected: () =>
        ["relay", "other"].map((id) => ({
          id,
          models: Object.fromEntries(
            catalog.filter((model) => model.provider.id === id).map((model) => [model.id, model]),
          ),
        })),
      defaultModel: () => undefined,
      default: () => ({}),
    }),
  }))
  mock.module("@/context/models", () => ({
    useModels: () => ({
      ready: () => true,
      find: (key: { providerID: string; modelID: string }) =>
        catalog.find((model) => model.provider.id === key.providerID && model.id === key.modelID),
      list: () => catalog,
      recent: {
        list: () => catalog.map((model) => ({ providerID: model.provider.id, modelID: model.id })),
        push: () => undefined,
      },
      setVisibility: () => undefined,
      variant: {
        get: (key: { providerID: string; modelID: string }) => preferences.get(`${key.providerID}/${key.modelID}`),
        set: (key: { providerID: string; modelID: string }, value: string | undefined) => {
          const id = `${key.providerID}/${key.modelID}`
          if (value === undefined) return preferences.delete(id)
          preferences.set(id, value)
        },
      },
    }),
  }))
  const persist = await import("@/utils/persist")
  const persisted = persist.persisted
  mock.module("@/utils/persist", () => ({
    ...persist,
    persisted: (...args: Parameters<typeof persist.persisted>) => {
      if (typeof args[0] !== "string" && args[0].key.includes("model-selection")) {
        return [...args[1], undefined, () => true]
      }
      return persisted(...args)
    },
  }))
  const local = await import("../src/context/local")
  LocalProvider = local.LocalProvider
  useLocal = local.useLocal
})

beforeEach(() => {
  params.id = undefined
  preferences.clear()
})

afterEach(() => {
  cleanups.splice(0).forEach((dispose) => dispose())
})

function selection() {
  const result: { local?: ReturnType<typeof useLocal> } = {}
  const host = document.createElement("div")
  cleanups.push(
    render(
      () =>
        createComponent(LocalProvider, {
          // Bun's hyperscript renderer needs a deferred child to enter the provider's context.
          // @ts-expect-error Solid's JSX.Element type excludes runtime-supported child accessors.
          get children() {
            return () => {
              result.local = useLocal()
              return null
            }
          },
        }),
      host,
    ),
  )
  if (!result.local) throw new Error("LocalProvider did not initialize")
  return result.local
}

test.each([undefined, "session-switch"])("switches GPT to target model defaults (%s)", async (sessionID) => {
  params.id = sessionID
  const local = selection()
  if (sessionID)
    local.session.restore({
      sessionID,
      agent: "build",
      model: { providerID: "relay", modelID: "gpt-5.2", variant: "xhigh" },
    })
  await local.model.variant.set("xhigh")
  await local.model.set({ providerID: "relay", modelID: "grok-4.7" })
  expect(local.model.current()?.id).toBe("grok-4.7")
  expect(local.model.variant.current()).toBeUndefined()
})

test("uses the target model's saved preference, not a supported source variant", async () => {
  preferences.set("relay/grok-4.7", "low")
  const local = selection()
  await local.model.variant.set("xhigh")
  await local.model.set({ providerID: "relay", modelID: "grok-4.7" })
  expect(local.model.variant.current()).toBe("low")
})

test("resolves the target agent configuration when returning to its model", async () => {
  const local = selection()
  await local.model.set({ providerID: "relay", modelID: "grok-4.7" })
  await local.model.variant.set("low")
  await local.model.set({ providerID: "relay", modelID: "gpt-5.2" })
  expect(local.model.variant.current()).toBe("xhigh")
})

test("retains the session variant when selecting the same provider and model", async () => {
  const local = selection()
  await local.model.variant.set("high")
  await local.model.set({ providerID: "relay", modelID: "gpt-5.2" })
  expect(local.model.variant.current()).toBe("high")
})

test("does not carry a variant between providers with the same model ID", async () => {
  const local = selection()
  await local.model.set({ providerID: "relay", modelID: "grok-4.7" })
  await local.model.variant.set("high")
  await local.model.set({ providerID: "other", modelID: "grok-4.7" })
  expect(local.model.variant.current()).toBeUndefined()
})

test("explicit default is not replaced by another session's saved preference", async () => {
  const local = selection()
  await local.model.set({ providerID: "relay", modelID: "grok-4.7" })
  await local.model.variant.set(undefined)
  preferences.set("relay/grok-4.7", "high")
  expect(local.model.variant.selected()).toBeNull()
  expect(local.model.variant.current()).toBeUndefined()
})

test("model cycling resolves the destination model preference", async () => {
  preferences.set("relay/grok-4.7", "low")
  const local = selection()
  await local.model.variant.set("xhigh")
  await local.model.cycle(1)
  expect(local.model.current()?.id).toBe("grok-4.7")
  expect(local.model.variant.current()).toBe("low")
})

test("switches to a model without reasoning variants", async () => {
  const local = selection()
  await local.model.variant.set("xhigh")
  await local.model.set({ providerID: "relay", modelID: "plain" })
  expect(local.model.variant.selected()).toBeUndefined()
  expect(local.model.variant.current()).toBeUndefined()
})

test("restores a session's own named variant", () => {
  params.id = "session-restore"
  const local = selection()
  local.session.restore({
    sessionID: params.id,
    agent: "build",
    model: { providerID: "relay", modelID: "grok-4.7", variant: "high" },
  })
  expect(local.model.current()?.id).toBe("grok-4.7")
  expect(local.model.variant.current()).toBe("high")
})

test("selecting the same model keeps an explicit default over agent configuration", async () => {
  const local = selection()
  await local.model.variant.set(undefined)
  preferences.set("relay/gpt-5.2", "high")
  await local.model.set({ providerID: "relay", modelID: "gpt-5.2" })
  expect(local.model.variant.selected()).toBeNull()
  expect(local.model.variant.current()).toBeUndefined()
})

test("late session restoration does not overwrite a model switch", async () => {
  params.id = "session-late-restore"
  const local = selection()
  await local.model.set({ providerID: "relay", modelID: "grok-4.7" })
  local.session.restore({
    sessionID: params.id,
    agent: "build",
    model: { providerID: "relay", modelID: "gpt-5.2", variant: "xhigh" },
  })
  expect(local.model.current()?.id).toBe("grok-4.7")
  expect(local.model.variant.current()).toBeUndefined()
})

test("draft promotion preserves the selected model and explicit default", async () => {
  const draft = selection()
  await draft.model.set({ providerID: "relay", modelID: "grok-4.7" })
  await draft.model.variant.set(undefined)
  draft.session.promote("/synthetic-repo", "session-handoff")
  params.id = "session-handoff"
  preferences.set("relay/grok-4.7", "high")
  const session = selection()
  expect(session.model.current()?.id).toBe("grok-4.7")
  expect(session.model.variant.selected()).toBeNull()
  expect(session.model.variant.current()).toBeUndefined()
})
