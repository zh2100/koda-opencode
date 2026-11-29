// Run only with test/preload.ts. This fixture never reads the user's database or credentials.
import path from "node:path"
import { createHash } from "node:crypto"
import { eq } from "drizzle-orm"
import { Context, DateTime, Effect, Layer } from "effect"
import { HttpRouter, HttpServer } from "effect/unstable/http"
import { Database } from "@opencode-ai/core/database/database"
import { LayerNode } from "@opencode-ai/core/effect/layer-node"
import { EventV2 } from "@opencode-ai/core/event"
import { SessionV2 } from "@opencode-ai/core/session"
import { SessionMessage } from "@opencode-ai/core/session/message"
import { SessionEvent } from "@opencode-ai/core/session/event"
import { SessionProjector } from "@opencode-ai/core/session/projector"
import { SessionInputTable, SessionMessageTable } from "@opencode-ai/core/session/sql"
import { ModelV2 } from "@opencode-ai/core/model"
import { ProviderV2 } from "@opencode-ai/core/provider"
import { PermissionSaved } from "@opencode-ai/core/permission/saved"
import { createRoutes } from "../../src/routes"

if (!process.env.OPENCODE_TEST_ROOT) throw new Error("Isolated preload is required")
const directory = path.join(process.env.OPENCODE_TEST_ROOT, "image-acceptance-project")
const original =
  "iVBORw0KGgoAAAANSUhEUgAAAIAAAABACAYAAADS1n9/AAAAmElEQVR4nO3SMREAIBDAsHeBGfwfrkAGQzNk79BZ+1y65ncABsAAGAADYAAMgAEwAAbAABgAA2AADIABMAAGwAAYAANgAAyAATAABsAAGAADYAAMgAEwAAbAABgAA2AADIABMAAGwAAYIM4AcQaIM0CcAeIMEGeAOAPEGSDOAHEGiDNAnAHiDBBngDgDxBkgzgBxBogzwG57+hBD7gnPb5gAAAAASUVORK5CYII="
const edited =
  "iVBORw0KGgoAAAANSUhEUgAAAIAAAABACAYAAADS1n9/AAAAmElEQVR4nO3SIQEAIBDAwNcEoH9EGkAMxE6cn9icvS5d8zsAA2AADIABMAAGwAAYAANgAAyAATAABsAAGAADYAAMgAEwAAbAABgAA2AADIABMAAGwAAYAANgAAyAATAABsAAGAADYAAMEGeAOAPEGSDOAHEGiDNAnAHiDBBngDgDxBkgzgBxBogzQJwB4gwQZ4A4A8QZYLc9Ai7j0KlPWXwAAAAASUVORK5CYII="
const received: { prompt: string; image: string; mask: string }[] = []
const unexpected: string[] = []
let large: string | undefined
const gates = new Map<string, ReturnType<typeof Promise.withResolvers<void>>>()
const upstream = Bun.serve({
  hostname: "127.0.0.1",
  port: 0,
  async fetch(request) {
    if (new URL(request.url).pathname !== "/v1/images/edits") {
      unexpected.push(request.url)
      return new Response("Only synthetic image editing is allowed", { status: 503 })
    }
    const form = await request.formData()
    const image = form.get("image")
    const mask = form.get("mask")
    if (!(image instanceof Blob) || !(mask instanceof Blob)) return new Response(null, { status: 400 })
    const prompt = String(form.get("prompt"))
    received.push({
      prompt,
      image: Buffer.from(await image.arrayBuffer()).toString("base64"),
      mask: Buffer.from(await mask.arrayBuffer()).toString("base64"),
    })
    if (prompt.startsWith("hold")) {
      const gate = Promise.withResolvers<void>()
      gates.set(prompt, gate)
      await gate.promise
    }
    return Response.json({ data: [{ b64_json: prompt.startsWith("large ") ? (large ?? edited) : edited }] })
  },
})
await Bun.write(
  path.join(directory, "opencode.json"),
  JSON.stringify({
    image_generation: { enabled: true, model: "fixture/image", api: "openai-images" },
    providers: {
      fixture: {
        api: { type: "aisdk", package: "@ai-sdk/openai-compatible", url: new URL("v1", upstream.url).href },
        request: { body: { apiKey: "synthetic-loopback-key" } },
        models: { image: { api: { id: "gpt-image-2.5-flare" } } },
      },
    },
  }),
)
const database = Database.layerFromPath(path.join(directory, "acceptance.sqlite"))
const app = HttpRouter.toWebHandler(
  createRoutes(undefined, [[Database.node, database]]).pipe(Layer.provide(HttpServer.layerServices)),
  { disableLogger: true },
)
const context = Context.make(PermissionSaved.Service, {
  list: () => Effect.die("Acceptance must not request saved permissions"),
  add: () => Effect.die("Acceptance must not add saved permissions"),
  remove: () => Effect.die("Acceptance must not remove saved permissions"),
})
const query = new URLSearchParams({ "location[directory]": directory })
const sessionID = SessionV2.ID.make("ses_real_image_acceptance")
const otherID = SessionV2.ID.make("ses_real_image_other")
for (const id of [sessionID, otherID]) {
  const response = await app.handler(
    new Request(`http://localhost/api/session?${query}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ id, location: { directory } }),
    }),
    context,
  )
  if (response.status !== 200) throw new Error(`Session fixture failed: ${await response.text()}`)
  const renamed = await app.handler(
    new Request(`http://localhost/api/session/${id}?${query}`, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ title: id === sessionID ? "Original acceptance session" : "Large receipt session" }),
    }),
    context,
  )
  if (renamed.status !== 200) throw new Error(`Session title fixture failed: ${await renamed.text()}`)
}
const messageID = SessionMessage.ID.make("msg_real_original")
const callID = "real-image-generation"
const projector = LayerNode.compile(LayerNode.group([EventV2.node, SessionProjector.node]), [[Database.node, database]])
await Effect.runPromise(
  Effect.scoped(
    Effect.gen(function* () {
      const events = yield* EventV2.Service
      yield* events.publish(SessionEvent.Prompted, {
        sessionID,
        messageID: SessionMessage.ID.make("msg_real_prompt"),
        timestamp: DateTime.makeUnsafe(Date.now() - 1),
        prompt: { text: "Draw a synthetic acceptance image" },
        delivery: "steer",
      })
      const step = { sessionID, assistantMessageID: messageID, timestamp: DateTime.makeUnsafe(Date.now()) }
      const tool = { ...step, callID, provider: { executed: false } }
      yield* events.publish(SessionEvent.Step.Started, {
        ...step,
        agent: "build",
        model: { providerID: ProviderV2.ID.make("fixture"), id: ModelV2.ID.make("image") },
      })
      yield* events.publish(SessionEvent.Tool.Input.Started, { ...tool, name: "image_generation" })
      yield* events.publish(SessionEvent.Tool.Called, { ...tool, tool: "image_generation", input: {} })
      yield* events.publish(SessionEvent.Tool.Success, {
        ...tool,
        structured: {},
        content: [{ type: "file", mime: "image/png", uri: `data:image/png;base64,${original}`, name: "original.png" }],
      })
    }).pipe(Effect.provide(projector)),
  ),
)
const port = Number(process.env.IMAGE_ACCEPTANCE_PORT ?? 3029)
const assets = process.env.IMAGE_ACCEPTANCE_ASSETS ?? path.resolve(import.meta.dir, "../../../app/dist")
Bun.serve({
  hostname: "127.0.0.1",
  port,
  idleTimeout: 255,
  async fetch(request) {
    const url = new URL(request.url)
    if (url.pathname === "/__acceptance") {
      const state = await Effect.runPromise(
        Effect.scoped(
          Effect.gen(function* () {
            const service = yield* Database.Service
            return {
              inputs: yield* service.db.select().from(SessionInputTable).all(),
              messages: yield* service.db
                .select()
                .from(SessionMessageTable)
                .where(eq(SessionMessageTable.session_id, sessionID))
                .all(),
            }
          }).pipe(Effect.provide(database)),
        ),
      )
      return Response.json({ directory, sessionID, otherID, original, edited, received, unexpected, ...state })
    }
    if (url.pathname === "/__acceptance/release" && request.method === "POST") {
      gates.get(await request.text())?.resolve()
      return Response.json({ ok: true })
    }
    if (url.pathname === "/__acceptance/large" && request.method === "POST") {
      large = await request.text()
      return Response.json({ bytes: Buffer.from(large, "base64").length })
    }
    if (url.pathname === "/__acceptance/tail" && request.method === "POST") {
      await Effect.runPromise(
        Effect.scoped(
          Effect.gen(function* () {
            const events = yield* EventV2.Service
            for (const index of Array.from({ length: 14 }, (_, index) => index)) {
              yield* events.publish(SessionEvent.Prompted, {
                sessionID,
                messageID: SessionMessage.ID.make(`msg_tail_user_${index}`),
                timestamp: DateTime.makeUnsafe(Date.now()),
                prompt: { text: `Unrelated tail conversation ${index}` },
                delivery: "steer",
              })
              yield* events.publish(SessionEvent.Step.Started, {
                sessionID,
                assistantMessageID: SessionMessage.ID.make(`msg_tail_assistant_${index}`),
                timestamp: DateTime.makeUnsafe(Date.now()),
                agent: "build",
                model: { providerID: ProviderV2.ID.make("fixture"), id: ModelV2.ID.make("image") },
              })
            }
          }).pipe(Effect.provide(projector)),
        ),
      )
      return Response.json({ ok: true })
    }
    if (url.pathname.startsWith("/api/") || url.pathname === "/global/health") return app.handler(request, context)
    // The standalone V2 router does not own these legacy, unrelated UI boot APIs.
    // Never substitute image editing, session/history or event responses here.
    if (["/experimental/resource", "/mcp", "/provider/auth", "/global/config", "/config"].includes(url.pathname))
      return Response.json({})
    if (["/skill", "/command", "/lsp", "/formatter"].includes(url.pathname)) return Response.json([])
    const file = Bun.file(path.join(assets, url.pathname))
    if (url.pathname !== "/" && (await file.exists())) return new Response(file)
    return new Response(Bun.file(path.join(assets, "index.html")))
  },
})
console.log(
  JSON.stringify({
    ready: true,
    port,
    directory,
    digest: createHash("sha256").update(Buffer.from(original, "base64")).digest("hex"),
  }),
)
