import { expect, test } from "bun:test"
import path from "node:path"
import { Schema } from "effect"
import { ImageEdit } from "@opencode-ai/protocol/groups/image-edit"
import { SessionMessage } from "@opencode-ai/core/session/message"
import { tmpdir } from "../../core/test/fixture/tmpdir"

const original = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGOoDrD5D8IAEMcEDQ5+L4sAAAAASUVORK5CYII="
const mask = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4nGOoDrBhqA6w+Q8AC8wDDvid+YgAAAAASUVORK5CYII="
const edited = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4nGOoDrD5Xx1gwwAAD8gDDo+nAZMAAAAASUVORK5CYII="
const State = Schema.Struct({
  receipts: Schema.Array(
    Schema.Struct({
      id: Schema.String,
      result: Schema.NullOr(Schema.Struct({ data: Schema.String })),
      published: Schema.Number,
      message: Schema.NullOr(Schema.Struct({ id: SessionMessage.ID })),
    }),
  ),
  messages: Schema.Array(Schema.Struct({ id: Schema.String, type: Schema.String })),
  inputs: Schema.Array(Schema.Unknown),
})

for (const boundary of ["reservation", "receipt", "published"]) {
  test(`actual HTTP dispatch survives process kill at ${boundary} without a second upstream call`, async () => {
    await using project = await tmpdir()
    const marker = path.join(project.path, "ready.json")
    const calls: { image: string; mask: string; prompt: string }[] = []
    const release = Promise.withResolvers<void>()
    const upstream = Bun.serve({
      hostname: "127.0.0.1",
      port: 0,
      async fetch(request) {
        if (new URL(request.url).pathname !== "/v1/images/edits") return new Response(null, { status: 503 })
        const form = await request.formData()
        const image = form.get("image")
        const mask = form.get("mask")
        if (!(image instanceof Blob) || !(mask instanceof Blob)) return new Response(null, { status: 400 })
        calls.push({
          image: Buffer.from(await image.arrayBuffer()).toString("base64"),
          mask: Buffer.from(await mask.arrayBuffer()).toString("base64"),
          prompt: String(form.get("prompt")),
        })
        if (boundary === "reservation") await release.promise
        return Response.json({ data: [{ b64_json: edited }] })
      },
    })
    await Bun.write(
      path.join(project.path, "opencode.json"),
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
    const workers: ReturnType<typeof Bun.spawn>[] = []
    const start = async (mode: string, output: string) => {
      const worker = Bun.spawn(
        [
          process.execPath,
          "--preload",
          "./test/preload.ts",
          "./test/fixture/image-edit-dispatch-crash-worker.ts",
          project.path,
          output,
          mode,
        ],
        {
          cwd: path.resolve(import.meta.dir, ".."),
          stdout: "ignore",
          stderr: "pipe",
        },
      )
      workers.push(worker)
      const errors = new Response(worker.stderr).text()
      await until(async () => {
        if (worker.exitCode !== null) throw new Error(`Worker failed: ${await errors}`)
        return Bun.file(output).exists()
      })
      return Schema.decodeUnknownSync(Schema.Struct({ url: Schema.String }))(await Bun.file(output).json()).url
    }
    const controller = new AbortController()
    try {
      const url = await start(boundary, marker)
      const query = new URLSearchParams({ "location[directory]": project.path })
      const send = (base: string, route: string, body?: object) =>
        fetch(new URL(`${route}${route.includes("?") ? "&" : "?"}${query}`, base), {
          method: body ? "POST" : "GET",
          headers: { "content-type": "application/json" },
          body: body ? JSON.stringify(body) : undefined,
        })
      const sessionID = "ses_dispatch_crash"
      expect((await send(url, "/api/session", { id: sessionID, location: { directory: project.path } })).status).toBe(
        200,
      )
      const target = await (async () => {
        const deadline = performance.now() + 15_000
        while (performance.now() < deadline) {
          const target = Schema.decodeUnknownSync(Schema.NullOr(ImageEdit.Target))(
            await (await send(url, "/api/image-edit/target")).json(),
          )
          if (target) return target
          await Bun.sleep(50)
        }
        throw new Error("Synthetic editor did not become ready")
      })()
      const input = Schema.decodeUnknownSync(ImageEdit.Request)({
        id: crypto.randomUUID(),
        scope: { type: "session", id: sessionID },
        source: { type: "upload", image: original },
        mask,
        target,
        confirmed: true,
        prompt: `crash at ${boundary}`,
      })
      const pending = fetch(new URL(`/api/image-edit?${query}`, url), {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(input),
        signal: controller.signal,
      }).then(
        () => "unexpected-response",
        () => "disconnected",
      )
      if (boundary === "reservation") await until(async () => calls.length === 1)
      if (boundary !== "reservation") await until(() => Bun.file(`${marker}.boundary`).exists())
      const state = Schema.decodeUnknownSync(State)(await (await fetch(new URL("/__state", url))).json())
      expect(state.receipts).toHaveLength(1)
      expect(state.receipts[0]?.result?.data).toBe(boundary === "reservation" ? undefined : edited)
      expect(state.receipts[0]?.published).toBe(boundary === "published" ? 1 : 0)
      const messageID = state.receipts[0]?.message?.id
      const first = workers[0]
      if (!first) throw new Error("Missing owned child")
      first.kill("SIGKILL")
      await first.exited
      controller.abort()
      expect(await pending).toBe("disconnected")
      release.resolve()
      const recovered = await start("recover", path.join(project.path, "recovered.json"))
      const lookup = `/api/image-edit/receipt?id=${input.id}&scopeType=session&scopeID=${sessionID}`
      const receipt = await (async () => {
        const deadline = performance.now() + 10_000
        while (performance.now() < deadline) {
          const receipt = Schema.decodeUnknownSync(ImageEdit.Receipt)(await (await send(recovered, lookup)).json())
          if (receipt.state === (boundary === "reservation" ? "unknown" : "published")) return receipt
          await Bun.sleep(50)
        }
        throw new Error("Receipt recovery did not converge")
      })()
      for (let attempt = 0; attempt < 2; attempt++) {
        expect(Schema.decodeUnknownSync(ImageEdit.Receipt)(await (await send(recovered, lookup)).json())).toEqual(
          receipt,
        )
        const retry = await send(recovered, "/api/image-edit", { ...input, reconcile: true })
        expect(retry.status).toBe(boundary === "reservation" ? 409 : 200)
        if (retry.ok) expect(Schema.decodeUnknownSync(ImageEdit.Result)(await retry.json()).messageID).toBe(messageID)
      }
      const exactRetry = await send(recovered, "/api/image-edit", input)
      expect(exactRetry.status).toBe(boundary === "reservation" ? 409 : 200)
      if (exactRetry.ok)
        expect(Schema.decodeUnknownSync(ImageEdit.Result)(await exactRetry.json()).messageID).toBe(messageID)
      const final = Schema.decodeUnknownSync(State)(await (await fetch(new URL("/__state", recovered))).json())
      expect(final.receipts).toHaveLength(1)
      expect(final.receipts[0]?.published).toBe(boundary === "reservation" ? 0 : 1)
      expect(final.messages).toHaveLength(boundary === "reservation" ? 0 : 1)
      if (boundary !== "reservation")
        expect(final.messages[0]).toMatchObject({ id: messageID, type: "image-edit-result" })
      expect(final.inputs).toEqual([])
      expect(calls).toEqual([{ image: original, mask, prompt: input.prompt }])
      if (boundary !== "reservation") expect(receipt.result).toMatchObject({ id: input.id, data: edited, messageID })
    } finally {
      controller.abort()
      release.resolve()
      await Promise.all(
        workers.map(async (worker) => {
          if (worker.exitCode === null) worker.kill("SIGKILL")
          await worker.exited
        }),
      )
      upstream.stop(true)
    }
  }, 60_000)
}

async function until(check: () => Promise<boolean>) {
  const deadline = performance.now() + 20_000
  while (!(await check())) {
    if (performance.now() > deadline) throw new Error("Timed out waiting for owned worker boundary")
    await Bun.sleep(20)
  }
}
