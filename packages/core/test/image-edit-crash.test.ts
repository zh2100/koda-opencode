import { expect, test } from "bun:test"
import path from "node:path"
import { tmpdir } from "./fixture/tmpdir"

for (const boundary of ["reservation", "receipt", "published"]) {
  test(`image publication survives a killed process at the ${boundary} boundary`, async () => {
    await using directory = await tmpdir()
    const database = path.join(directory.path, "crash.sqlite")
    const marker = path.join(directory.path, "seed.json")
    const recovered = path.join(directory.path, "recovered.json")
    const id = crypto.randomUUID()
    const spawn = (mode: string, output: string) =>
      Bun.spawn(
        [
          process.execPath,
          "--preload",
          "./test/preload.ts",
          "./test/fixture/image-edit-crash-worker.ts",
          database,
          mode,
          output,
          id,
        ],
        { cwd: path.resolve(import.meta.dir, ".."), stdout: "pipe", stderr: "pipe" },
      )
    const first = spawn(boundary, marker)
    try {
      const deadline = performance.now() + 15_000
      while (!(await Bun.file(marker).exists())) {
        if (first.exitCode !== null) throw new Error(`Worker exited: ${await new Response(first.stderr).text()}`)
        if (performance.now() > deadline) throw new Error("Worker did not reach durable boundary")
        await Bun.sleep(25)
      }
      first.kill("SIGKILL")
      await first.exited
      const next = spawn("recover", recovered)
      try {
        const output = new Response(next.stderr).text()
        expect(await next.exited).toBe(0)
        expect(await output).not.toContain("error:")
        const state = await Bun.file(recovered).json()
        expect(state.inputs).toEqual([])
        expect(state.row.id).toBe(id)
        if (boundary === "reservation") {
          expect(state.row.result).toBeNull()
          expect(state.row.published).toBe(0)
          expect(state.messages).toEqual([])
          return
        }
        expect(state.row.published).toBe(1)
        expect(state.messages).toHaveLength(1)
        expect(state.messages[0]).toMatchObject({ id: "msg_process_crash_result", type: "image-edit-result" })
        expect(state.messages[0].data.editID).toBe(id)
        expect(state.row.result.data).toBe(
          "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4nGOoDrD5Xx1gwwAAD8gDDo+nAZMAAAAASUVORK5CYII=",
        )
      } finally {
        if (next.exitCode === null) next.kill("SIGKILL")
        await next.exited
      }
    } finally {
      if (first.exitCode === null) first.kill("SIGKILL")
      await first.exited
    }
  }, 30_000)
}
