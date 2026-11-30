import { expect } from "bun:test"
import { Effect } from "effect"
import { Catalog } from "@opencode-ai/core/catalog"
import { Integration } from "@opencode-ai/core/integration"
import { ProviderV2 } from "@opencode-ai/core/provider"
import { ModelV2 } from "@opencode-ai/core/model"
import { ProviderPlugins } from "@opencode-ai/core/plugin/provider"
import { testEffect } from "../lib/effect"
import { PluginTestLayer } from "./fixture"

testEffect(PluginTestLayer).effect("legacy config cannot restore hosted providers or their model endpoints", () => Effect.gen(function* () {
  const catalog = yield* Catalog.Service
  const integration = yield* Integration.Service
  const hosted = Integration.ID.make("opencode-go")
  yield* integration.transform((draft) => draft.update(hosted, (item) => { item.name = "Historical" }))
  expect(yield* integration.get(hosted)).toBeUndefined()
  const local = ProviderV2.ID.make("custom")
  const model = ModelV2.ID.make("chat")
  yield* catalog.transform((draft) => {
    draft.provider.update(ProviderV2.ID.opencode, () => {})
    draft.model.update(local, model, (item) => { item.api.url = "https://opencode.ai/zen/v1" })
  })
  expect(yield* catalog.provider.get(ProviderV2.ID.opencode)).toBeUndefined()
  expect(yield* catalog.provider.get(local)).toBeDefined()
  expect(yield* catalog.model.get(local, model)).toBeUndefined()
  expect(ProviderPlugins.some((plugin) => plugin.id === "opencode")).toBe(false)
}))
