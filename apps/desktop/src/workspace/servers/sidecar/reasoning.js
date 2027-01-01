// Managed by Koda Desktop. Server plugin (packages/plugin/src/promise/model.ts).
// Koda's original packages/core/src/relay-capability.ts described the upstream
// model, independent of the name the user gave their OpenAI-compatible relay.
const basic = ["low", "medium", "high"]
const extended = [...basic, "xhigh"]
const full = [...extended, "max"]
const standard = new Set(["none", "minimal", ...full])
// Ultra is archived. Keep the ordinary catalog and legacy migration helpers,
// but do not create a managed Ultra choice.
const ultraArchived = true
// The companion service adds the managed choice after configuration overlays.
// These are never API effort values.
const ultraIDs = new Set(["ultra", "native-ultra", "koda-ultra"])

function upstreamID(model) {
  // A provider prefix or an OpenRouter route suffix isn't part of the model
  // family. Koda 1 also stored custom:<vendor>:<escaped upstream ID>.
  const raw = (model.modelID || model.id).toLowerCase().replace(/^custom:[^:]+:/, "")
  return raw.split(/\/|%2f/).at(-1).split(":")[0]
}

function efforts(id, compatible) {
  // Match the major version as a number. Only the original Luna is limited;
  // 6.3 Astra, new 6.x releases and later generations inherit the same tiers.
  const gpt = /^gpt-(\d+)(?=[.:-]|$)/.exec(id)
  if (gpt && Number(gpt[1]) >= 6) {
    if (/^gpt-6-luna(?:-fast)?$/.test(id)) return basic
    if (/^gpt-6\.1-terra(?:-fast)?$/.test(id)) return ["none", ...full]
    return full
  }

  // Native Anthropic, Gemini, etc. use their own thinking/budget protocols.
  // The old relay rules apply only to the OpenAI-compatible route.
  if (!compatible) return
  if (/^(?:gpt-5\b|o[1-4]\b|chatgpt-)/.test(id)) {
    if (/luna/.test(id)) return basic
    if (/sol|astra/.test(id)) return extended
    if (/chat(?:-|$)/.test(id)) return []
    return /mini|compact|spark|auto-review/.test(id) ? basic : extended
  }
  if (/^grok\b/.test(id)) {
    if (/^grok-4\.[67]$/.test(id)) return extended
    if (/non-reasoning|imagine|image|video/.test(id)) return []
    return /build/.test(id) ? ["medium", "high"] : ["medium", "high", "xhigh"]
  }
  if (/^claude\b/.test(id)) return /haiku/.test(id) ? ["high"] : ["high", "xhigh"]
  if (/^gemini\b/.test(id)) return /flash/.test(id) ? ["low"] : ["low", "high"]
  if (/^kimi\b/.test(id)) return ["medium", "high"]
}

function variants(model, pkg, tiers) {
  const current = model.variants ?? []
  // packages/core/src/variant.ts: OpenRouter uses nested settings. A named
  // preset with a different dialect must not change OpenAI's ordinary tiers.
  const nested = pkg === "@opencode/ai/providers/openrouter" ||
    (!isOpenAI(pkg) && current.some(v => v.settings?.reasoning?.effort))
  const result = tiers.map(effort => {
    const original = current.find(v => v.id === effort)
    if (original && (original.settings || original.body || original.headers)) return original
    // packages/core/src/variant.ts: the protocol lowers reasoningEffort to
    // reasoning_effort for Chat Completions and reasoning.effort for Responses.
    const settings = nested ? { reasoning: { effort } } : { reasoningEffort: effort }
    return { id: effort, settings }
  })
  // Preserve unrelated named presets (for instance a provider's priority tier).
  // `ultra`, `native-ultra` and `koda-ultra` are Koda selector names, not
  // provider effort values. A stale config must not keep an old `ultra`
  // overlay alive after the canonical xhigh tier has been projected.
  const presets = current.filter(v => !standard.has(v.id) &&
    !(tiers.includes("xhigh") && ultraIDs.has(v.id)))
  // An empty list triggers the CLI's automatic low/medium/high fallback for
  // configured models. A no-op Default keeps non-reasoning relays at Default.
  if (!tiers.length && !presets.length) return [{ id: "default" }]
  return result.concat(presets)
}

function isOpenAI(pkg) {
  return /(?:^|\/)(?:openai(?:-compatible)?|azure)(?:-responses|\/responses|\/chat)?$/.test(pkg)
}

// packages/core/src/config/plugin/provider.ts applies capabilities and named
// presets *after* model transforms. Resolve a missing ID against that final
// catalog, before packages/core/src/model-resolver.ts rejects unknown IDs.
// Selecting the existing variant reuses its full overlay (summary, encrypted
// reasoning, headers, etc.) without copying or mutating shared settings.
async function resolveEffort(ctx, event) {
  const ref = event.model
  // ref.id may be a local alias. Only the resolved catalog has the upstream
  // model ID and the merged provider/model overrides, even for ordinary tiers.
  const { data } = await ctx.model.list()
  const model = data.find(m => m.providerID === ref.providerID && m.id === ref.id)
  if (!model || (model.type && model.type !== "chat")) return
  const tiers = efforts(upstreamID(model), false)
  if (!tiers) return

  const named = model.variants?.find(v => v.id === ref.variant)
  // Older Koda services used the provider-facing ID `ultra` for Extra High.
  // Treat that ID as a retired alias even when its stale named preset is still
  // present. The managed `koda-ultra` entry remains distinct when it is valid.
  const legacy = ref.variant === "ultra" || ref.variant === "native-ultra"
  const fallback = legacy || (ref.variant === "koda-ultra" && !named)
  const selected = fallback ? extraHigh(model, tiers) : named

  // Raw body overlays win over semantic settings, including extraBody from
  // AI SDK configurations. Keep explicit presets intact; fail before dispatch
  // if an OpenAI route would receive an unsupported Koda value.
  const effective = effortFields(model, selected)
  const values = Object.values(effective).filter(value => value !== undefined)
  if ((isOpenAI(model.package) || model.package === "@opencode/ai/providers/openrouter") &&
      values.some(value => ultraIDs.has(value))) {
    throw new Error("Koda: unsupported reasoning effort. Check the model, variant, body and extraBody overrides for Ultra.")
  }
  if (!fallback) return
  if (selected && (!isExtraHigh(selected) || values.some(value => value !== "xhigh"))) {
    throw new Error("Koda: the Extra High preset conflicts with a reasoning override. Select another effort or check the model configuration.")
  }
  // packages/ai/src/providers/openai-compatible.ts defaults to Chat. Raw
  // options in the other protocol's dialect pass through unchanged in 2.6.7.
  if (selected && isOpenAI(model.package)) {
    const chat = /\/(?:openai-compatible|chat)$/.test(model.package)
    if (chat ? effective.nested !== undefined || effective.responses !== undefined :
        effective.chat !== undefined || effective.snake !== undefined) {
      throw new Error("Koda: the Extra High preset uses a different API format. Check the reasoning fields for this model.")
    }
  }
  // packages/core/src/session/runner/model.ts compares the returned ref to
  // the original. Replace it, including when falling back to the default.
  event.model = { ...ref, variant: selected?.id }
}

function extraHigh(model, tiers) {
  if (!tiers.includes("xhigh")) return
  return model.variants?.find(v => v.id === "xhigh") ??
    model.variants?.find(v => v.id === "ultra" && isExtraHigh(v))
}

function isExtraHigh(variant) {
  return Object.values(effortFields(variant)).includes("xhigh")
}

function effortFields(model, variant) {
  // packages/core/src/aisdk-native.ts mergeOverlay merges nested fields.
  const sources = [variant?.body, model.body, variant?.settings?.extraBody, model.settings?.extraBody]
  return {
    chat: sources.find(s => s?.reasoning_effort !== undefined)?.reasoning_effort,
    responses: sources.find(s => s?.reasoning?.effort !== undefined)?.reasoning.effort,
    // Provider.nativeSettings also forwards unknown keys verbatim.
    snake: variant?.settings?.reasoning_effort ?? model.settings?.reasoning_effort,
    effort: variant?.settings?.reasoningEffort ?? model.settings?.reasoningEffort,
    nested: variant?.settings?.reasoning?.effort ?? model.settings?.reasoning?.effort,
  }
}

// Bundled by the companion CLI as well. Only the final model snapshot can
// distinguish an existing named preset from the virtual desktop choice.
export function ultraCandidate(model) {
  if (ultraArchived) return
  if (!model.enabled || (model.type && model.type !== "chat") || !model.capabilities?.tools) return
  if (!/^gpt-6\.(?:3-astra|1-terra)(?:-fast)?$/.test(upstreamID(model))) return
  if (!/^@opencode\/ai\/providers\/(?:openai-compatible(?:\/responses)?|openai\/(?:chat|responses))$/.test(model.package)) return
  if (model.variants.some(v => v.id === "koda-ultra")) return
  const extra = model.variants.filter(v => v.id === "xhigh")
  if (extra.length !== 1 || !isExtraHigh(extra[0])) return
  const fields = effortFields(model, extra[0])
  if (Object.values(fields).some(v => v !== undefined && v !== "xhigh")) return
  if (model.package.endsWith("/responses") ? fields.chat !== undefined || fields.snake !== undefined :
      fields.nested !== undefined || fields.responses !== undefined) return
  return { ...structuredClone(extra[0]), id: "koda-ultra" }
}

export default {
  id: "koda.reasoning",
  async setup(ctx) {
    // packages/core/src/config/plugin/provider.ts: configured models are in
    // the provider snapshot already. Explicit user overrides are applied last.
    await ctx.model.transform(editor => {
      for (const model of editor.list()) {
        if (model.type && model.type !== "chat") continue
        const pkg = model.package ?? editor.provider.get(model.providerID)?.provider.package ?? ""
        const compatible = /(?:^|\/)openai-compatible(?:-responses|\/responses)?$/.test(pkg)
        const tiers = efforts(upstreamID(model), compatible)
        if (!tiers) continue
        editor.update(model.providerID, model.id, draft => {
          draft.variants = variants(draft, pkg, tiers)
        })
      }
    })
    // Older external runtimes can still use the corrected ordinary catalog.
    if (ctx.session?.hook && ctx.model.list) {
      await ctx.session.hook("experimental.model.resolve", event => resolveEffort(ctx, event))
    }
  },
}
