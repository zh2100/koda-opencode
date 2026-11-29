// Test-only boundary gate. Production dispatch, receipt persistence and publication stay unchanged.
import path from "node:path"
import { rename } from "node:fs/promises"
import { Context, Effect, Layer } from "effect"
import { HttpRouter, HttpServer } from "effect/unstable/http"
import { Database } from "@opencode-ai/core/database/database"
import { makeGlobalNode } from "@opencode-ai/core/effect/app-node"
import { LayerNode } from "@opencode-ai/core/effect/layer-node"
import { EventV2 } from "@opencode-ai/core/event"
import { PermissionSaved } from "@opencode-ai/core/permission/saved"
import { MaskedImageEditTable, SessionInputTable, SessionMessageTable } from "@opencode-ai/core/session/sql"
import { createRoutes } from "../../src/routes"

const directory = process.argv[2]
const marker = process.argv[3]
const mode = process.argv[4]
if (!process.env.OPENCODE_TEST_ROOT || !directory || !marker || !mode)
  throw new Error("Isolated preload, directory, marker and mode are required")
const database = Database.layerFromPath(path.join(directory, "dispatch.sqlite"))
const gated = makeGlobalNode({
  service: EventV2.Service,
  deps: [],
  layer: Layer.effect(
    EventV2.Service,
    Effect.gen(function* () {
      const events = yield* EventV2.Service
      const pause = Effect.promise(() => Bun.write(`${marker}.boundary`, mode)).pipe(Effect.andThen(Effect.never))
      return EventV2.Service.of({
        ...events,
        publish: (definition, data, options) =>
          Effect.gen(function* () {
            const image = definition.type === "session.next.image.edit.result"
            if (image && mode === "receipt") yield* pause
            const event = yield* events.publish(definition, data, options)
            if (image && mode === "published") yield* pause
            return event
          }),
      })
    }),
  ).pipe(Layer.provide(LayerNode.compile(EventV2.node, [[Database.node, database]]))),
})
const app = HttpRouter.toWebHandler(
  createRoutes(undefined, [
    [Database.node, database],
    ...(mode === "recover" ? [] : [[EventV2.node, gated] satisfies [typeof EventV2.node, typeof gated]]),
  ]).pipe(Layer.provide(HttpServer.layerServices)),
  { disableLogger: true },
)
const context = Context.make(PermissionSaved.Service, {
  list: () => Effect.die("Unexpected permission read"),
  add: () => Effect.die("Unexpected permission write"),
  remove: () => Effect.die("Unexpected permission removal"),
})
const server = Bun.serve({
  hostname: "127.0.0.1",
  port: 0,
  idleTimeout: 255,
  async fetch(request) {
    if (new URL(request.url).pathname === "/__state") {
      return Response.json(
        await Effect.runPromise(
          Effect.scoped(
            Effect.gen(function* () {
              const service = yield* Database.Service
              return {
                receipts: yield* service.db.select().from(MaskedImageEditTable).all(),
                messages: yield* service.db.select().from(SessionMessageTable).all(),
                inputs: yield* service.db.select().from(SessionInputTable).all(),
              }
            }).pipe(Effect.provide(database)),
          ),
        ),
      )
    }
    return app.handler(request, context)
  },
})
// Initialize the complete actual router (including its recovery consumer) before announcing readiness.
const health = await fetch(new URL("/api/health", server.url))
if (!health.ok) throw new Error(`Router startup failed: ${health.status}`)
// File existence is the parent's readiness signal; never expose a partial JSON write.
await Bun.write(`${marker}.tmp`, JSON.stringify({ url: server.url.href }))
await rename(`${marker}.tmp`, marker)
