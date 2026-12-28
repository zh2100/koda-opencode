// Managed by Koda Desktop. Server plugin (packages/plugin/src/promise/model.ts).
// Koda's original packages/core/src/relay-capability.ts described the upstream
// model, independent of the name the user gave their OpenAI-compatible relay.
const basic = ["low", "medium", "high"]
const extended = [...basic, "xhigh"]
const full = [...extended, "max", "ultra"]
const standard = new Set(["none", "minimal", ...full, "native-ultra"])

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
  // Older relay catalogs saved xhigh as "ultra". Keep those wire IDs usable
  // without changing the meaning of an existing selection on a modern model.
  const ultra = current.find(v => v.id === "ultra")
  const meaning = ultra?.body?.reasoning_effort ?? ultra?.body?.reasoning?.effort ??
    ultra?.settings?.reasoningEffort ?? ultra?.settings?.reasoning?.effort
  const legacy = meaning === "xhigh" || (meaning === undefined && /^custom:[^:]+:/.test(model.id))
  const nested = pkg === "@opencode/ai/providers/openrouter" || current.some(v => v.settings?.reasoning?.effort)
  const result = tiers.map(effort => {
    const id = legacy && effort === "xhigh" ? "ultra" : legacy && effort === "ultra" ? "native-ultra" : effort
    const original = current.find(v => v.id === id)
    if (original && (original.settings || original.body || original.headers)) return original
    // packages/core/src/variant.ts: the protocol lowers reasoningEffort to
    // reasoning_effort for Chat Completions and reasoning.effort for Responses.
    const settings = nested ? { reasoning: { effort } } : { reasoningEffort: effort }
    return { id, settings }
  })
  // Preserve unrelated named presets (for instance a provider's priority tier).
  const presets = current.filter(v => !standard.has(v.id))
  // An empty list triggers the CLI's automatic low/medium/high fallback for
  // configured models. A no-op Default keeps non-reasoning relays at Default.
  if (!tiers.length && !presets.length) return [{ id: "default" }]
  return result.concat(presets)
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
  },
}
