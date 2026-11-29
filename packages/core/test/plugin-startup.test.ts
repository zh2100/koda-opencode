import { expect } from "bun:test"
import { Deferred, Effect, Exit, Fiber, Layer } from "effect"
import { TestClock } from "effect/testing"
import { PluginStartup } from "../src/plugin/startup"
import { testEffect } from "./lib/effect"

const it = testEffect(PluginStartup.layer)

it.effect("shares readiness without letting one cancelled waiter cancel initialization", () =>
  Effect.gen(function* () {
    const startup = yield* PluginStartup.Service
    const first = yield* startup.await.pipe(Effect.forkChild)
    const second = yield* startup.await.pipe(Effect.forkChild)
    yield* Fiber.interrupt(first)
    yield* startup.complete(Exit.succeed(undefined))
    yield* Fiber.join(second)
    yield* startup.await
    // Completion is one-shot: a later failure cannot close a mature catalog.
    yield* startup.complete(Exit.die("late failure"))
    yield* startup.await
  }),
)

it.effect("times out only the waiter, allowing later initialization to finish", () =>
  Effect.gen(function* () {
    const startup = yield* PluginStartup.Service
    const waiting = yield* startup.await.pipe(Effect.flip, Effect.forkChild)
    yield* TestClock.adjust("30 seconds")
    expect(yield* Fiber.join(waiting)).toMatchObject({ category: "startup-timeout" })
    yield* startup.complete(Exit.succeed(undefined))
    yield* startup.await
  }),
)

for (const [name, exit] of [
  ["failure", Exit.fail("failure")],
  ["defect", Exit.die("defect")],
  ["interruption", Exit.interrupt()],
] as const) {
  it.effect(`completes failed readiness for ${name}`, () =>
    Effect.gen(function* () {
      const startup = yield* PluginStartup.Service
      const started = yield* Deferred.make<void>()
      const task = yield* Deferred.succeed(started, undefined).pipe(
        Effect.andThen(Effect.never),
        Effect.onExit(() => startup.complete(exit)),
        Effect.forkChild,
      )
      yield* Deferred.await(started)
      yield* Fiber.interrupt(task)
      expect(yield* startup.await.pipe(Effect.flip)).toMatchObject({ category: "startup-failed" })
    }),
  )
}

it.effect("does not reuse a completed signal in a new location scope", () =>
  Effect.gen(function* () {
    const first = yield* PluginStartup.Service
    yield* first.complete(Exit.succeed(undefined))
    yield* Effect.gen(function* () {
      const second = yield* PluginStartup.Service
      const waiting = yield* second.await.pipe(Effect.flip, Effect.forkChild)
      yield* TestClock.adjust("30 seconds")
      expect(yield* Fiber.join(waiting)).toMatchObject({ category: "startup-timeout" })
      yield* first.await
    }).pipe(Effect.provide(Layer.fresh(PluginStartup.layer)))
  }),
)
