export * as PluginStartup from "./startup"

import { Context, Deferred, Effect, Exit, Layer, Schema } from "effect"
import { makeLocationNode } from "../effect/app-node"

export class StartupError extends Schema.TaggedErrorClass<StartupError>()("Plugin.StartupError", {
  category: Schema.Literals(["startup-failed", "startup-timeout"]),
}) {}

export interface Interface {
  readonly await: Effect.Effect<void, StartupError>
  readonly complete: (exit: Exit.Exit<void, unknown>) => Effect.Effect<void>
}

export class Service extends Context.Service<Service, Interface>()("@opencode/PluginStartup") {}

export const layer = Layer.effect(
  Service,
  Effect.gen(function* () {
    const ready = yield* Deferred.make<void, StartupError>()
    return Service.of({
      await: Deferred.await(ready).pipe(
        Effect.timeoutOrElse({
          duration: "30 seconds",
          orElse: () => new StartupError({ category: "startup-timeout" }),
        }),
      ),
      complete: (exit) =>
        (Exit.isSuccess(exit)
          ? Deferred.succeed(ready, undefined)
          : Deferred.fail(ready, new StartupError({ category: "startup-failed" }))
        ).pipe(Effect.asVoid),
    })
  }),
)

/** Explicit policy for embeddings that supply an already-materialized catalog and agents. */
export const readyLayer = Layer.succeed(Service, Service.of({ await: Effect.void, complete: () => Effect.void }))
export const node = makeLocationNode({ service: Service, layer, deps: [] })
