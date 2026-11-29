import { expect, test } from "bun:test"
import { createSidecarLifecycle, deferQuit } from "./sidecar-lifecycle"

test("repeated quit waits for an in-flight IPC stop before letting Electron continue once", async () => {
  const sidecars = createSidecarLifecycle()
  const release = Promise.withResolvers<void>()
  const started = Promise.withResolvers<void>()
  const finished = Promise.withResolvers<void>()
  const events: string[] = []
  await sidecars.start(
    async () => ({
      stop: async () => {
        events.push("stop")
        started.resolve()
        await release.promise
      },
    }),
    (cli) => cli,
  )
  const ipc = sidecars.stop()
  await started.promise
  const quit = deferQuit(
    sidecars.close,
    () => {
      events.push("quit")
      quit(event)
      finished.resolve()
    },
    (err) => events.push(String(err)),
  )
  const event = { preventDefault: () => events.push("prevent") }
  quit(event)
  quit(event)
  expect(events).toEqual(["stop", "prevent", "prevent"])
  release.resolve()
  await Promise.all([ipc, finished.promise])
  expect(events).toEqual(["stop", "prevent", "prevent", "quit"])
})

test("quit claims a late startup listener without launching a queued restart", async () => {
  const sidecars = createSidecarLifecycle()
  const starting = Promise.withResolvers<void>()
  const release = Promise.withResolvers<void>()
  const events: string[] = []
  const launch = () =>
    sidecars.start(
      async () => {
        events.push("launch")
        starting.resolve()
        await release.promise
        return {
          stop: async () => {
            events.push("stop")
          },
        }
      },
      (cli) => cli,
    )
  const initial = launch()
  await starting.promise
  const restart = launch()
  const close = sidecars.close()
  release.resolve()
  await initial
  await expect(restart).rejects.toThrow("shutting down")
  await close
  expect(events).toEqual(["launch", "stop"])
})

test("failed shutdown reports its error and releases the quit gate", async () => {
  const failure = new Error("service stop failed")
  const finished = Promise.withResolvers<void>()
  const errors: unknown[] = []
  const quit = deferQuit(
    () => Promise.reject(failure),
    finished.resolve,
    (error) => errors.push(error),
  )
  const event = { preventDefault() {} }
  quit(event)
  await finished.promise
  quit(event)
  expect(errors).toEqual([failure])
})
