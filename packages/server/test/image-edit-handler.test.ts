import { expect, test } from "bun:test"
import { createHash } from "node:crypto"
import { asc, eq } from "drizzle-orm"
import path from "node:path"
import { Context, DateTime, Effect, Layer, Schema } from "effect"
import { HttpRouter, HttpServer } from "effect/unstable/http"
import { Database } from "@opencode-ai/core/database/database"
import { LayerNode } from "@opencode-ai/core/effect/layer-node"
import { EventV2 } from "@opencode-ai/core/event"
import { Global } from "@opencode-ai/core/global"
import { ModelV2 } from "@opencode-ai/core/model"
import { PermissionSaved } from "@opencode-ai/core/permission/saved"
import { ProviderV2 } from "@opencode-ai/core/provider"
import { SessionV2 } from "@opencode-ai/core/session"
import { SessionEvent } from "@opencode-ai/core/session/event"
import { SessionMessage } from "@opencode-ai/core/session/message"
import { SessionProjector } from "@opencode-ai/core/session/projector"
import { MaskedImageEditTable, SessionMessageTable, SessionTable } from "@opencode-ai/core/session/sql"
import { ImageEdit } from "@opencode-ai/protocol/groups/image-edit"
import { tmpdir } from "../../core/test/fixture/tmpdir"
import { createRoutes } from "../src/routes"

// Synthetic 2 × 1 RGBA images. The first mask pixel is transparent; the second is opaque.
const original = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGOoDrD5D8IAEMcEDQ5+L4sAAAAASUVORK5CYII="
const mask = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4nGOoDrBhqA6w+Q8AC8wDDvid+YgAAAAASUVORK5CYII="
const edited = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4nGOoDrD5Xx1gwwAAD8gDDo+nAZMAAAAASUVORK5CYII="
const partialAlpha =
  "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4nGOoDrCprw6wYQAADUgCjhuu+6sAAAAASUVORK5CYII="
const wrongSize = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGOoDrBhAAADWQEI7YHdVAAAAABJRU5ErkJggg=="

test("masked edit automatically follows generation settings without probing a provider", async () => {
  await using settings = await tmpdir()
  await using relay = await tmpdir()
  await using disabled = await tmpdir()
  await using unavailable = await tmpdir()
  await using unsupported = await tmpdir()
  await using unknown = await tmpdir()
  const received: string[] = []
  const upstream = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    fetch: (request) => {
      received.push(request.method)
      return new Response(null, { status: 500 })
    },
  })
  const model = "openai/gpt-image-2.5-flare"
  const generation = { enabled: true, api: "openai-images", model }
  const provider = (url: string) => ({
    openai: {
      api: { type: "aisdk", package: "@ai-sdk/openai", url },
      request: { body: { apiKey: "synthetic-key" } },
      models: { "gpt-image-2.5-flare": {}, "gpt-image-1.5": {} },
    },
  })
  const app = HttpRouter.toWebHandler(
    createRoutes("edit-test", [[Global.node, Global.layerWith({ config: settings.path })]]).pipe(
      Layer.provide(HttpServer.layerServices),
    ),
    { disableLogger: true },
  )
  const context = Context.make(PermissionSaved.Service, {
    list: () => Effect.die("Diagnostics must not request saved permissions"),
    add: () => Effect.die("Diagnostics must not add saved permissions"),
    remove: () => Effect.die("Diagnostics must not remove saved permissions"),
  })
  const request = (directory: string) => {
    const query = new URLSearchParams({ "location[directory]": directory })
    return app.handler(
      new Request(`http://localhost/api/image-edit/status?${query}`, {
        headers: { authorization: `Basic ${Buffer.from("opencode:edit-test").toString("base64")}` },
      }),
      context,
    )
  }
  const status = async (directory: string, expected: ImageEdit.Status["generation"]["state"]) => {
    const deadline = performance.now() + 10_000
    while (performance.now() < deadline) {
      const response = await request(directory)
      expect(response.status).toBe(200)
      const text = await response.text()
      expect(text).not.toContain("synthetic-key")
      const result = Schema.decodeUnknownSync(Schema.fromJsonString(ImageEdit.Status))(text)
      if (result.generation.state === expected) return result
      await Bun.sleep(50)
    }
    throw new Error(`Generation status did not become ${expected}`)
  }
  try {
    // Legacy global image settings still participate when the location does not override them.
    await Bun.write(path.join(settings.path, "config.json"), JSON.stringify({ image_generation: generation }))
    await Bun.write(
      path.join(settings.path, "opencode.json"),
      JSON.stringify({
        providers: provider("https://api.openai.com/v1"),
      }),
    )
    await Bun.write(
      path.join(relay.path, "opencode.json"),
      JSON.stringify({ providers: provider(new URL("v1", upstream.url).href) }),
    )
    await Bun.write(
      path.join(disabled.path, "opencode.json"),
      JSON.stringify({ image_generation: { ...generation, enabled: false } }),
    )
    await Bun.write(
      path.join(unavailable.path, "opencode.json"),
      JSON.stringify({
        image_generation: { ...generation, model: "missing/image" },
        image_edit: { model: "missing/editor", protocol: "openai-mask" },
      }),
    )
    await Bun.write(
      path.join(unsupported.path, "opencode.json"),
      JSON.stringify({
        image_generation: { ...generation, api: "google-gemini" },
        image_edit: { model, protocol: "openai-mask" },
      }),
    )
    await Bun.write(
      path.join(unknown.path, "opencode.json"),
      JSON.stringify({
        providers: { openai: { models: { "gpt-image-2.5-flare": { api: { id: "unknown-wire-image" } } } } },
      }),
    )
    const official = await status(settings.path, "documented")
    expect(official).toMatchObject({
      generation: { model, state: "documented" },
      editor: { state: "configured", source: "generation", target: { model, protocol: "openai-mask" } },
    })
    expect(await status(relay.path, "compatible")).toMatchObject({
      generation: { model, state: "compatible" },
      editor: {
        state: "configured",
        source: "generation",
        target: { model, endpoint: new URL("v1/images/edits", upstream.url).href },
      },
    })
    expect(await status(disabled.path, "disabled")).toEqual({
      appendResults: true,
      generation: { model, state: "disabled" },
      editor: { state: "unconfigured" },
    })
    expect(await status(unavailable.path, "unavailable")).toEqual({
      appendResults: true,
      generation: { model: "missing/image", state: "unavailable" },
      editor: { state: "unconfigured" },
    })
    expect(await status(unsupported.path, "unsupported")).toEqual({
      appendResults: true,
      generation: { model, state: "unsupported" },
      editor: { state: "unconfigured" },
    })
    expect(await status(unknown.path, "unknown")).toEqual({
      appendResults: true,
      generation: { model, state: "unknown" },
      editor: { state: "unconfigured" },
    })
    await Bun.write(
      path.join(settings.path, "config.json"),
      JSON.stringify({ image_generation: { ...generation, model: "openai/gpt-image-1.5" } }),
    )
    const changed = await status(settings.path, "documented")
    expect(changed).toMatchObject({
      generation: { model: "openai/gpt-image-1.5", state: "documented" },
      editor: { state: "configured", source: "generation", target: { model: "openai/gpt-image-1.5" } },
    })
    if (official.editor.state !== "configured" || changed.editor.state !== "configured")
      throw new Error("Missing automatic editor")
    expect(changed.editor.target.binding).not.toBe(official.editor.target.binding)
    await Bun.write(
      path.join(settings.path, "config.json"),
      JSON.stringify({ image_generation: { ...generation, enabled: false } }),
    )
    expect(await status(settings.path, "disabled")).toEqual({
      appendResults: true,
      generation: { model, state: "disabled" },
      editor: { state: "unconfigured" },
    })
    if (official.editor.state !== "configured") throw new Error("Missing automatic editor")
    const query = new URLSearchParams({ "location[directory]": settings.path })
    const stale = await app.handler(
      new Request(`http://localhost/api/image-edit?${query}`, {
        method: "POST",
        headers: {
          "content-type": "application/json",
          authorization: `Basic ${Buffer.from("opencode:edit-test").toString("base64")}`,
        },
        body: JSON.stringify({
          id: crypto.randomUUID(),
          scope: { type: "draft", id: crypto.randomUUID() },
          source: { type: "upload", image: original },
          mask,
          prompt: "synthetic stale target",
          confirmed: true,
          target: official.editor.target,
        }),
      }),
      context,
    )
    expect(stale.status).toBe(400)
    expect(received).toEqual([])
  } finally {
    upstream.stop(true)
    await app.dispose()
  }
}, 30_000)

test("masked edit routes send only the confirmed bytes, reconcile without dispatch, and keep versions isolated", async () => {
  await using project = await tmpdir()
  await using other = await tmpdir()
  const received: { path: string; method: string; auth: string | null; form: FormData }[] = []
  const waiting = Promise.withResolvers<void>()
  const release = Promise.withResolvers<void>()
  const sessionWaiting = Promise.withResolvers<void>()
  const sessionRelease = Promise.withResolvers<void>()
  const upstream = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    async fetch(request): Promise<Response> {
      const url = new URL(request.url)
      const pathname = url.pathname
      if (pathname !== "/v1/images/edits" || request.method !== "POST") {
        received.push({ path: pathname, method: request.method, auth: null, form: new FormData() })
        return new Response(null, { status: 404 })
      }
      const form = await request.formData()
      received.push({ path: pathname, method: request.method, auth: request.headers.get("authorization"), form })
      if (form.get("prompt") === "hold") {
        waiting.resolve()
        await release.promise
      }
      if (form.get("prompt") === "hold session") {
        sessionWaiting.resolve()
        await sessionRelease.promise
      }
      if (form.get("prompt") === "redirect") return Response.redirect(new URL("/result", url))
      if (form.get("prompt") === "return a URL") return Response.json({ data: [{ url: new URL("/result", url) }] })
      if (form.get("prompt") === "invalid receipt") return Response.json({ data: [{ b64_json: "iVBORw0KGgo=" }] })
      return Response.json({ data: [{ b64_json: form.get("prompt") === "branch from A" ? original : edited }] })
    },
  })
  const database = Database.layerFromPath(path.join(project.path, "receipts.sqlite"))
  const openApp = () =>
    HttpRouter.toWebHandler(
      createRoutes("edit-test", [[Database.node, database]]).pipe(Layer.provide(HttpServer.layerServices)),
      { disableLogger: true },
    )
  const app = openApp()
  const context = Context.make(PermissionSaved.Service, {
    list: () => Effect.die("Masked editing must not request saved permissions"),
    add: () => Effect.die("Masked editing must not add saved permissions"),
    remove: () => Effect.die("Masked editing must not remove saved permissions"),
  })
  const send = (
    pathname: string,
    body?: object,
    directory = project.path,
    auth = true,
    workspace?: string,
    server = app,
    signal?: AbortSignal,
  ) => {
    const url = new URL(pathname, "http://localhost")
    url.searchParams.set("location[directory]", directory)
    if (workspace) url.searchParams.set("location[workspace]", workspace)
    return server.handler(
      new Request(url, {
        method: body ? "POST" : "GET",
        headers: {
          "content-type": "application/json",
          ...(auth ? { authorization: `Basic ${Buffer.from("opencode:edit-test").toString("base64")}` } : {}),
        },
        body: body ? JSON.stringify(body) : undefined,
        signal,
      }),
      context,
    )
  }
  const route = "/api/image-edit"
  try {
    await Bun.write(
      path.join(project.path, "opencode.json"),
      JSON.stringify({
        image_generation: { enabled: true, model: "fixture/image", api: "openai-images" },
        providers: {
          fixture: {
            api: { type: "aisdk", package: "@ai-sdk/openai-compatible", url: new URL("v1", upstream.url).href },
            request: { body: { apiKey: "loopback-fixture-key" } },
            models: { image: { api: { id: "gpt-image-2.5-flare" } } },
          },
        },
      }),
    )
    expect((await send(`${route}/target`, undefined, project.path, false)).status).toBe(401)
    expect((await send(`${route}/status`, undefined, project.path, false)).status).toBe(401)
    expect(await (await send(`${route}/target`, undefined, other.path)).json()).toBeNull()
    // The location's provider catalog is populated by the background plugin boot.
    const target = await (async () => {
      const deadline = performance.now() + 10_000
      while (performance.now() < deadline) {
        const response = await send(`${route}/target`)
        expect(response.status).toBe(200)
        const text = await response.text()
        expect(text).not.toContain("loopback-fixture-key")
        const target = Schema.decodeUnknownSync(Schema.fromJsonString(Schema.NullOr(ImageEdit.Target)))(text)
        if (target) return target
        await Bun.sleep(50)
      }
      throw new Error("Configured loopback editor did not become available")
    })()
    expect(target).toMatchObject({ model: "fixture/image", endpoint: new URL("v1/images/edits", upstream.url).href })
    expect(await (await send(`${route}/status`)).json()).toEqual({
      appendResults: true,
      generation: { model: "fixture/image", state: "compatible" },
      editor: { state: "configured", target, source: "generation" },
    })
    const input = {
      id: crypto.randomUUID(),
      scope: { type: "draft", id: crypto.randomUUID() },
      source: { type: "upload", image: original },
      target,
      confirmed: true,
      mask,
      prompt: "hold",
    } satisfies ImageEdit.Request
    expect((await send(route, { ...input, confirmed: false })).status).toBe(400)
    expect((await send(route, { ...input, reconcile: true })).status).toBe(409)
    expect((await send(route, { ...input, target: { ...target, binding: "stale" } })).status).toBe(400)
    for (const invalid of [original, partialAlpha, wrongSize, "iVBORw0KGgo="])
      expect((await send(route, { ...input, mask: invalid })).status).toBe(400)
    expect(received).toHaveLength(0)

    const first = send(route, input)
    await Promise.race([
      waiting.promise,
      first.then((response) => {
        throw new Error(`Finished before dispatch: ${response.status}`)
      }),
    ])
    expect((await send(route, input)).status).toBe(409)
    expect((await send(route, { ...input, reconcile: true })).status).toBe(409)
    release.resolve()
    const receipt = { id: input.id, mime: "image/png", data: edited }
    expect(await (await first).json()).toEqual(receipt)
    expect(await (await send(route, { ...input, reconcile: true })).json()).toEqual(receipt)
    expect((await send(route, { ...input, prompt: "different" })).status).toBe(409)
    expect((await send(route, input, other.path)).status).toBe(409)
    expect(received).toHaveLength(1)
    expect(received[0]).toMatchObject({ path: "/v1/images/edits", method: "POST", auth: "Bearer loopback-fixture-key" })
    const form = received[0].form
    expect([...form.keys()].sort()).toEqual(["image", "mask", "model", "n", "prompt"])
    expect(form.get("model")).toBe("gpt-image-2.5-flare")
    expect(form.get("n")).toBe("1")
    expect(form.get("prompt")).toBe("hold")
    for (const entry of [
      { field: "image", data: original },
      { field: "mask", data: mask },
    ]) {
      const file = form.get(entry.field)
      if (!(file instanceof Blob)) throw new Error(`Missing multipart ${entry.field}`)
      expect(file.type).toBe("image/png")
      expect(Buffer.from(await file.arrayBuffer()).toString("base64")).toBe(entry.data)
    }

    const next = { ...input, id: crypto.randomUUID(), source: { type: "edit", id: input.id }, prompt: "next" }
    expect((await send(route, { ...next, scope: { type: "draft", id: crypto.randomUUID() } })).status).toBe(400)
    expect(await (await send(route, next)).json()).toEqual({ ...receipt, id: next.id })
    const previous = received[1].form.get("image")
    if (!(previous instanceof Blob)) throw new Error("Missing previous image")
    expect(Buffer.from(await previous.arrayBuffer()).toString("base64")).toBe(edited)
    for (const prompt of ["redirect", "return a URL", "invalid receipt"]) {
      const attempt = { ...input, id: crypto.randomUUID(), prompt }
      expect((await send(route, attempt)).status).toBe(503)
      expect((await send(route, { ...attempt, reconcile: true })).status).toBe(409)
    }
    expect(received.map((request) => request.path)).toEqual(Array(5).fill("/v1/images/edits"))

    const sessionID = SessionV2.ID.make(`ses_masked_${crypto.randomUUID()}`)
    const otherID = SessionV2.ID.make(`ses_masked_${crypto.randomUUID()}`)
    for (const id of [sessionID, otherID]) {
      expect((await send("/api/session", { id, location: { directory: project.path } })).status).toBe(200)
    }
    const messageID = SessionMessage.ID.create()
    const callID = "masked-test-generation"
    const projector = LayerNode.compile(LayerNode.group([EventV2.node, SessionProjector.node]), [
      [Database.node, database],
    ])
    await Effect.runPromise(
      Effect.scoped(
        Effect.gen(function* () {
          const events = yield* EventV2.Service
          const step = { sessionID, assistantMessageID: messageID, timestamp: DateTime.makeUnsafe(1) }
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
            content: [{ type: "file", mime: "image/png", uri: `data:image/png;base64,${original}` }],
          })
        }).pipe(Effect.provide(projector)),
      ),
    )
    const generated = {
      ...input,
      id: crypto.randomUUID(),
      prompt: "edit the projected image",
      scope: { type: "session", id: sessionID },
      source: {
        type: "generated",
        messageID,
        callID,
        digest: createHash("sha256").update(Buffer.from(original, "base64")).digest("hex"),
      },
    } satisfies ImageEdit.Request
    const history = `/api/session/${sessionID}/message`
    const before = await send(history)
    expect(before.status).toBe(200)
    const visible = await before.json()
    expect((await send(route, { ...generated, scope: { type: "session", id: otherID } })).status).toBe(400)
    expect((await send(route, generated, project.path, true, "wrk_masked_other")).status).toBe(400)
    expect((await send(route, { ...generated, source: { ...generated.source, digest: "0".repeat(64) } })).status).toBe(
      400,
    )
    expect((await send(route, { ...generated, source: { ...generated.source, callID: "other-call" } })).status).toBe(
      400,
    )
    expect(received).toHaveLength(5)
    const published = Schema.decodeUnknownSync(ImageEdit.Result)(await (await send(route, generated)).json())
    expect(published).toMatchObject({ ...receipt, id: generated.id })
    expect(published.messageID).toBeDefined()
    const projectedImage = received[5]?.form.get("image")
    if (!(projectedImage instanceof Blob)) throw new Error("Missing projected image")
    expect(Buffer.from(await projectedImage.arrayBuffer()).toString("base64")).toBe(original)
    const after = await (await send(history)).json()
    expect(JSON.stringify(after)).toContain('"type":"image-edit-result"')
    expect(JSON.stringify(after)).toContain(published.messageID ?? "missing-message-id")
    expect(JSON.stringify(after)).not.toContain(edited)
    expect(after).not.toEqual(visible)
    expect(await (await send(route, { ...generated, reconcile: true })).json()).toEqual(published)
    expect(await (await send(history)).json()).toEqual(after)
    const lookup = `${route}/receipt?${new URLSearchParams({ id: generated.id, scopeType: "session", scopeID: sessionID })}`
    expect(await (await send(lookup)).json()).toEqual({ id: generated.id, state: "published", result: published })
    expect((await send(lookup, undefined, other.path)).status).toBe(400)
    expect((await send(lookup, undefined, project.path, false)).status).toBe(401)
    const chained = Schema.decodeUnknownSync(ImageEdit.Result)(
      await (
        await send(route, {
          ...generated,
          id: crypto.randomUUID(),
          source: { type: "edit", id: published.id },
          prompt: "continue from B",
        })
      ).json(),
    )
    const branched = Schema.decodeUnknownSync(ImageEdit.Result)(
      await (
        await send(route, {
          ...generated,
          id: crypto.randomUUID(),
          prompt: "branch from A",
        })
      ).json(),
    )
    if (!published.messageID || !chained.messageID || !branched.messageID)
      throw new Error("Missing published message identity")
    const publishedMessageIDs = [published.messageID, chained.messageID, branched.messageID]
    for (const [index, expected] of [
      [6, edited],
      [7, original],
    ] as const) {
      const file = received[index]?.form.get("image")
      if (!(file instanceof Blob)) throw new Error("Missing historical source")
      expect(Buffer.from(await file.arrayBuffer()).toString("base64")).toBe(expected)
    }
    const all = Schema.decodeUnknownSync(Schema.Struct({ data: Schema.Array(SessionMessage.Message) }))(
      await (await send(history)).json(),
    ).data.toReversed()
    expect(all.map((message) => message.id)).toEqual([messageID, ...publishedMessageIDs])
    expect(all.map((message) => message.seq)).toEqual(
      [...all.map((message) => message.seq)].sort((a, b) => (a ?? 0) - (b ?? 0)),
    )
    expect(await (await send(`/api/session/${sessionID}/input`)).json()).toMatchObject({ data: { inputs: [] } })

    // Simulate a process stopping after transaction one: receipt + outbox exist,
    // but no publication was attempted. Also retain a reservation with no receipt.
    const pendingID = crypto.randomUUID()
    const reservedID = crypto.randomUUID()
    const pendingMessageID = SessionMessage.ID.create()
    await Effect.runPromise(
      Effect.scoped(
        Effect.gen(function* () {
          const db = yield* Database.Service
          const row = yield* db.db
            .select()
            .from(MaskedImageEditTable)
            .where(eq(MaskedImageEditTable.id, published.id))
            .get()
          if (!row?.message) return yield* Effect.die("Missing publication fixture")
          yield* db.db
            .insert(MaskedImageEditTable)
            .values({
              ...row,
              id: pendingID,
              published: 0,
              message: { ...row.message, id: pendingMessageID, editID: pendingID },
            })
            .run()
          yield* db.db
            .insert(MaskedImageEditTable)
            .values({ id: reservedID, scope: row.scope, session_id: sessionID, fingerprint: "reserved-only" })
            .run()
        }).pipe(Effect.provide(database)),
      ),
    )

    await app.dispose()
    const reopened = openApp()
    try {
      expect(
        await (await send(route, { ...generated, reconcile: true }, project.path, true, undefined, reopened)).json(),
      ).toEqual(published)
      expect(await (await send(lookup, undefined, project.path, true, undefined, reopened)).json()).toEqual({
        id: generated.id,
        state: "published",
        result: published,
      })
      const pendingLookup = `${route}/receipt?${new URLSearchParams({ id: pendingID, scopeType: "session", scopeID: sessionID })}`
      const deadline = performance.now() + 5000
      while (true) {
        const receipt = Schema.decodeUnknownSync(ImageEdit.Receipt)(
          await (await send(pendingLookup, undefined, project.path, true, undefined, reopened)).json(),
        )
        if (receipt.state === "published") {
          expect(receipt.result?.messageID).toBe(pendingMessageID)
          break
        }
        if (performance.now() > deadline) throw new Error("Pending receipt was not recovered")
        await Bun.sleep(50)
      }
      const reservedLookup = `${route}/receipt?${new URLSearchParams({ id: reservedID, scopeType: "session", scopeID: sessionID })}`
      expect(await (await send(reservedLookup, undefined, project.path, true, undefined, reopened)).json()).toEqual({
        id: reservedID,
        state: "unknown",
      })
      const restartedTarget = await (async () => {
        const deadline = performance.now() + 10_000
        while (performance.now() < deadline) {
          const target = Schema.decodeUnknownSync(Schema.NullOr(ImageEdit.Target))(
            await (await send(`${route}/target`, undefined, project.path, true, undefined, reopened)).json(),
          )
          if (target) return target
          await Bun.sleep(50)
        }
        throw new Error("Restarted editor did not become available")
      })()
      const restarted = Schema.decodeUnknownSync(ImageEdit.Result)(
        await (
          await send(
            route,
            {
              ...generated,
              target: restartedTarget,
              id: crypto.randomUUID(),
              source: { type: "edit", id: published.id },
              prompt: "B after restart",
            },
            project.path,
            true,
            undefined,
            reopened,
          )
        ).json(),
      )
      if (!restarted.messageID) throw new Error("Missing restarted message identity")
      const restartedMessageID = restarted.messageID
      const file = received[8]?.form.get("image")
      if (!(file instanceof Blob)) throw new Error("Missing B after restart")
      expect(Buffer.from(await file.arrayBuffer()).toString("base64")).toBe(edited)
      expect(received.map((request) => request.path)).toEqual(Array(9).fill("/v1/images/edits"))
      await Effect.runPromise(
        Effect.scoped(
          Effect.gen(function* () {
            const db = yield* Database.Service
            const rows = yield* db.db
              .select()
              .from(SessionMessageTable)
              .where(eq(SessionMessageTable.session_id, sessionID))
              .orderBy(asc(SessionMessageTable.seq))
              .all()
            expect(rows.map((row) => row.id)).toEqual([
              messageID,
              ...publishedMessageIDs,
              pendingMessageID,
              restartedMessageID,
            ])
          }).pipe(Effect.provide(database)),
        ),
      )
      // An unsent upload is not promoted as a user prompt. Even after its HTTP
      // waiter disconnects, the admitted task retains its receipt without publishing
      // into a target that became read-only while the provider was running.
      const upload = {
        ...generated,
        target: restartedTarget,
        id: crypto.randomUUID(),
        scope: { type: "session" as const, id: otherID },
        source: { type: "upload" as const, image: original },
        prompt: "hold session",
      }
      const controller = new AbortController()
      const disconnected = send(route, upload, project.path, true, undefined, reopened, controller.signal).catch(
        () => undefined,
      )
      await sessionWaiting.promise
      controller.abort()
      await Effect.runPromise(
        Effect.scoped(
          Effect.gen(function* () {
            const db = yield* Database.Service
            yield* db.db
              .update(SessionTable)
              .set({ metadata: { scheduledApprovalMode: "plan" } })
              .where(eq(SessionTable.id, otherID))
              .run()
          }).pipe(Effect.provide(database)),
        ),
      )
      sessionRelease.resolve()
      const uploadLookup = `${route}/receipt?${new URLSearchParams({ id: upload.id, scopeType: "session", scopeID: otherID })}`
      const waitReceipt = async (state: ImageEdit.Receipt["state"]) => {
        const deadline = performance.now() + 5000
        while (performance.now() < deadline) {
          const receipt = Schema.decodeUnknownSync(ImageEdit.Receipt)(
            await (await send(uploadLookup, undefined, project.path, true, undefined, reopened)).json(),
          )
          if (receipt.state === state) return receipt
          await Bun.sleep(50)
        }
        throw new Error(`Upload receipt did not become ${state}`)
      }
      const pending = await waitReceipt("generated")
      expect(pending.result?.messageID).toBeUndefined()
      expect(received).toHaveLength(10)
      await Effect.runPromise(
        Effect.scoped(
          Effect.gen(function* () {
            const db = yield* Database.Service
            expect(
              yield* db.db.select().from(SessionMessageTable).where(eq(SessionMessageTable.session_id, otherID)).all(),
            ).toEqual([])
            yield* db.db.update(SessionTable).set({ metadata: {} }).where(eq(SessionTable.id, otherID)).run()
          }).pipe(Effect.provide(database)),
        ),
      )
      const uploaded = await waitReceipt("published")
      expect(uploaded.result?.messageID).toBeDefined()
      if (!uploaded.result?.messageID) throw new Error("Missing uploaded message identity")
      const uploadedMessageID = uploaded.result.messageID
      expect(received).toHaveLength(10)
      await disconnected
      await Effect.runPromise(
        Effect.scoped(
          Effect.gen(function* () {
            const db = yield* Database.Service
            yield* db.db
              .update(SessionTable)
              .set({ revert: { messageID: uploadedMessageID } })
              .where(eq(SessionTable.id, otherID))
              .run()
          }).pipe(Effect.provide(database)),
        ),
      )
      expect((await send(uploadLookup, undefined, project.path, true, undefined, reopened)).status).toBe(400)
      await Effect.runPromise(
        Effect.scoped(
          Effect.gen(function* () {
            const db = yield* Database.Service
            yield* db.db.update(SessionTable).set({ revert: null }).where(eq(SessionTable.id, otherID)).run()
          }).pipe(Effect.provide(database)),
        ),
      )
      expect((await waitReceipt("published")).result?.messageID).toBe(uploadedMessageID)
      expect(
        (
          await send(
            route,
            { ...upload, id: crypto.randomUUID(), prompt: "invalid receipt" },
            project.path,
            true,
            undefined,
            reopened,
          )
        ).status,
      ).toBe(503)
      await Effect.runPromise(
        Effect.scoped(
          Effect.gen(function* () {
            const db = yield* Database.Service
            const rows = yield* db.db
              .select()
              .from(SessionMessageTable)
              .where(eq(SessionMessageTable.session_id, otherID))
              .all()
            expect(rows.map((row) => row.type)).toEqual(["image-edit-result"])
            yield* db.db.delete(SessionTable).where(eq(SessionTable.id, otherID)).run()
          }).pipe(Effect.provide(database)),
        ),
      )
      expect((await send(uploadLookup, undefined, project.path, true, undefined, reopened)).status).toBe(400)
      expect(received).toHaveLength(11)
      const concurrent = [crypto.randomUUID(), crypto.randomUUID()].map((id) => ({
        ...generated,
        id,
        target: restartedTarget,
        prompt: "Two independent confirmations",
      }))
      const results = await Promise.all(
        concurrent.map(async (input) =>
          Schema.decodeUnknownSync(ImageEdit.Result)(
            await (await send(route, input, project.path, true, undefined, reopened)).json(),
          ),
        ),
      )
      expect(new Set(results.map((result) => result.messageID)).size).toBe(2)
      expect(results.every((result) => result.messageID !== undefined)).toBe(true)
      expect(received).toHaveLength(13)
      const concurrentHistory = Schema.decodeUnknownSync(Schema.Struct({ data: Schema.Array(SessionMessage.Message) }))(
        await (await send(history, undefined, project.path, true, undefined, reopened)).json(),
      ).data
      for (const result of results)
        expect(concurrentHistory.filter((message) => message.id === result.messageID)).toHaveLength(1)

      // Keep both source A and result B outside the newest HTTP page, behind
      // unrelated conversation turns. The editor must resolve durable sources,
      // not depend on the caller having loaded their parent message.
      await Effect.runPromise(
        Effect.scoped(
          Effect.gen(function* () {
            const events = yield* EventV2.Service
            for (const index of [0, 1, 2]) {
              yield* events.publish(SessionEvent.Prompted, {
                sessionID,
                messageID: SessionMessage.ID.create(),
                timestamp: DateTime.makeUnsafe(100 + index),
                delivery: "steer",
                prompt: { text: `Unrelated later turn ${index}`, files: [], agents: [] },
              })
              yield* events.publish(SessionEvent.Step.Started, {
                sessionID,
                assistantMessageID: SessionMessage.ID.create(),
                timestamp: DateTime.makeUnsafe(200 + index),
                agent: "build",
                model: { providerID: ProviderV2.ID.make("fixture"), id: ModelV2.ID.make("image") },
              })
            }
          }).pipe(Effect.provide(projector)),
        ),
      )
      const network = Bun.serve({
        hostname: "127.0.0.1",
        port: 0,
        fetch: (request) => reopened.handler(request, context),
      })
      const controllers: AbortController[] = []
      const http = (route: string, body?: object, signal?: AbortSignal) => {
        const url = new URL(route, network.url)
        url.searchParams.set("location[directory]", project.path)
        return fetch(url, {
          method: body ? "POST" : "GET",
          signal,
          headers: {
            "content-type": "application/json",
            authorization: `Basic ${Buffer.from("opencode:edit-test").toString("base64")}`,
          },
          body: body ? JSON.stringify(body) : undefined,
        })
      }
      const pageSchema = Schema.Struct({
        data: Schema.Array(SessionMessage.Message),
        cursor: Schema.Struct({
          next: Schema.optional(Schema.NullOr(Schema.String)),
          previous: Schema.optional(Schema.NullOr(Schema.String)),
        }),
      })
      const page = async (query: string) =>
        Schema.decodeUnknownSync(pageSchema)(await (await http(`${history}?${query}`)).json())
      try {
        const newest = await page("limit=3&order=desc")
        expect(newest.data.map((message) => message.type)).toEqual(["assistant", "user", "assistant"])
        expect(newest.data.some((message) => message.id === messageID || message.id === published.messageID)).toBe(
          false,
        )
        const ordered: SessionMessage.Message[] = []
        const cursors = new Set<string>()
        const pages: (readonly SessionMessage.Message[])[] = []
        for (let query = "limit=3&order=asc"; ; ) {
          const current = await page(query)
          if (!current.data.length) break
          pages.push(current.data)
          ordered.push(...current.data)
          if (!current.cursor.next) throw new Error("Missing nonempty page cursor")
          expect(cursors.has(current.cursor.next)).toBe(false)
          cursors.add(current.cursor.next)
          query = `limit=3&cursor=${encodeURIComponent(current.cursor.next)}`
        }
        expect(new Set(ordered.map((message) => message.id)).size).toBe(ordered.length)
        expect(ordered.slice(0, 4).map((message) => message.id)).toEqual([messageID, ...publishedMessageIDs])
        expect(ordered.slice(-6).map((message) => message.type)).toEqual([
          "user",
          "assistant",
          "user",
          "assistant",
          "user",
          "assistant",
        ])
        expect(pages.findIndex((messages) => messages.some((message) => message.id === messageID))).toBeLessThan(
          pages.length - 1,
        )
        expect(ordered.map((message) => message.seq)).toEqual(
          ordered.map((message) => message.seq).toSorted((a, b) => (a ?? 0) - (b ?? 0)),
        )
        const older = await page(`limit=3&cursor=${encodeURIComponent(newest.cursor.next ?? "")}`)
        const returned = await page(`limit=3&cursor=${encodeURIComponent(older.cursor.previous ?? "")}`)
        expect(returned.data).toEqual(newest.data)
        const inputSchema = Schema.Struct({ data: Schema.Struct({ inputs: Schema.Array(Schema.Unknown) }) })
        const baselineInputs = Schema.decodeUnknownSync(inputSchema)(
          await (await http(`/api/session/${sessionID}/input`)).json(),
        ).data.inputs
        const after = ordered.at(-1)?.seq
        if (after === undefined) throw new Error("Missing durable tail sequence")
        const liveController = new AbortController()
        controllers.push(liveController)
        const subscription = http(`/api/session/${sessionID}/event?after=${after}`, undefined, liveController.signal)
        const live = Schema.decodeUnknownSync(ImageEdit.Result)(
          await (
            await http(route, {
              ...generated,
              id: crypto.randomUUID(),
              target: restartedTarget,
              source: { type: "edit", id: published.id },
              prompt: "B behind an older page",
            })
          ).json(),
        )
        if (!live.messageID) throw new Error("Missing live result identity")
        const liveResponse = await subscription
        expect(liveResponse.status).toBe(200)
        expect(liveResponse.headers.get("content-type")).toContain("text/event-stream")
        const liveEvent = await readImageEvent(liveResponse, live.id)
        liveController.abort()
        expect(liveEvent.data.message.id).toBe(live.messageID)
        const lastSequence = liveEvent.durable?.seq
        if (lastSequence === undefined) throw new Error("Missing replay position")
        const offline = Schema.decodeUnknownSync(ImageEdit.Result)(
          await (
            await http(route, {
              ...generated,
              id: crypto.randomUUID(),
              target: restartedTarget,
              prompt: "A while SSE disconnected",
            })
          ).json(),
        )
        if (!offline.messageID) throw new Error("Missing offline result identity")
        const missed = Schema.decodeUnknownSync(
          Schema.Struct({ data: Schema.Array(SessionEvent.Durable), hasMore: Schema.Boolean }),
        )(await (await http(`/api/session/${sessionID}/history?after=${lastSequence}&limit=1`)).json())
        expect(missed.data).toHaveLength(1)
        expect(missed.hasMore).toBe(false)
        const reconnect = new AbortController()
        controllers.push(reconnect)
        const replayed = await readImageEvent(
          await http(`/api/session/${sessionID}/event?after=${lastSequence}`, undefined, reconnect.signal),
          offline.id,
        )
        reconnect.abort()
        const missedEvent = missed.data[0]
        if (missedEvent?.type !== "session.next.image.edit.result") throw new Error("Missing image history event")
        expect(replayed).toEqual(missedEvent)
        expect(replayed.data.message.id).toBe(offline.messageID)
        const historyPage = Schema.Struct({ data: Schema.Array(SessionEvent.Durable), hasMore: Schema.Boolean })
        const firstHistory = Schema.decodeUnknownSync(historyPage)(
          await (await http(`/api/session/${sessionID}/history?after=${after}&limit=1`)).json(),
        )
        expect(firstHistory.hasMore).toBe(true)
        expect(firstHistory.data).toEqual([liveEvent])
        const secondHistory = Schema.decodeUnknownSync(historyPage)(
          await (await http(`/api/session/${sessionID}/history?after=${lastSequence}&limit=1`)).json(),
        )
        expect(secondHistory.hasMore).toBe(false)
        expect(secondHistory.data).toEqual([replayed])
        expect((await page("limit=2&order=desc")).data.map((message) => message.id)).toEqual([
          offline.messageID,
          live.messageID,
        ])
        expect(
          Schema.decodeUnknownSync(inputSchema)(await (await http(`/api/session/${sessionID}/input`)).json()).data
            .inputs,
        ).toEqual(baselineInputs)
        for (const result of [live, offline]) {
          expect(
            Schema.decodeUnknownSync(ImageEdit.Receipt)(
              await (await http(`${route}/receipt?id=${result.id}&scopeType=session&scopeID=${sessionID}`)).json(),
            ).result,
          ).toEqual(result)
        }
        expect(received).toHaveLength(15)
        for (const [index, expected] of [
          [13, edited],
          [14, original],
        ] as const) {
          const file = received[index]?.form.get("image")
          if (!(file instanceof Blob)) throw new Error("Missing paginated source bytes")
          expect(Buffer.from(await file.arrayBuffer()).toString("base64")).toBe(expected)
        }
      } finally {
        controllers.forEach((controller) => controller.abort())
        network.stop(true)
      }
    } finally {
      await reopened.dispose()
    }
  } finally {
    release.resolve()
    sessionRelease.resolve()
    await upstream.stop(true)
    await app.dispose()
  }
}, 30_000)

async function readImageEvent(response: Response, editID: string) {
  if (!response.body) throw new Error("Missing SSE response body")
  const reader = response.body.getReader()
  const decoder = new TextDecoder()
  let buffer = ""
  try {
    while (true) {
      const chunk = await reader.read()
      if (chunk.done) throw new Error("SSE ended before image result")
      buffer += decoder.decode(chunk.value, { stream: true }).replaceAll("\r\n", "\n")
      for (let end = buffer.indexOf("\n\n"); end !== -1; end = buffer.indexOf("\n\n")) {
        const frame = buffer.slice(0, end)
        buffer = buffer.slice(end + 2)
        const data = frame
          .split("\n")
          .filter((line) => line.startsWith("data:"))
          .map((line) => line.slice(5).trimStart())
          .join("\n")
        if (!data) continue
        const event = Schema.decodeUnknownSync(Schema.fromJsonString(SessionEvent.Durable))(data)
        if (event.type === "session.next.image.edit.result" && event.data.message.editID === editID) return event
      }
    }
  } finally {
    await reader.cancel()
  }
}
