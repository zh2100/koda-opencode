export * as ImageEditPublication from "./image-edit-publication"

import { and, eq, isNotNull } from "drizzle-orm"
import { Context, DateTime, Effect, Fiber, Layer, Schedule, Schema } from "effect"
import { Database } from "./database/database"
import { makeGlobalNode } from "./effect/app-node"
import { EventV2 } from "./event"
import { SessionEvent } from "./session/event"
import { SessionMessage } from "./session/message"
import { SessionProjector } from "./session/projector"
import { MaskedImageEditTable } from "./session/sql"
import { SessionStore } from "./session/store"

export interface Interface {
  readonly publish: (id: string) => Effect.Effect<SessionMessage.ID | undefined>
  readonly fork: <A, E>(task: Effect.Effect<A, E>) => Effect.Effect<Fiber.Fiber<A, E>>
}

export class Service extends Context.Service<Service, Interface>()("@opencode/ImageEditPublication") {}

const layer = Layer.effect(
  Service,
  Effect.gen(function* () {
    const database = yield* Database.Service
    const events = yield* EventV2.Service
    const store = yield* SessionStore.Service
    const db = database.db
    const scope = yield* Effect.scope
    const read = (id: string) =>
      db.select().from(MaskedImageEditTable).where(eq(MaskedImageEditTable.id, id)).get().pipe(Effect.orDie)

    const publish = Effect.fn("ImageEditPublication.publish")(function* (id: string) {
      const row = yield* read(id)
      if (!row?.result || !row.message || !row.session_id) return
      const message = Schema.decodeUnknownSync(SessionMessage.ImageEditResult)(row.message)
      if (row.published) {
        const stored = yield* store.message(message.id)
        return stored?.sessionID === row.session_id &&
          stored.message.type === "image-edit-result" &&
          stored.message.editID === id
          ? message.id
          : undefined
      }
      // This hook runs inside the event/projector transaction. A competing consumer,
      // deletion, or a newly read-only target rolls the entire publication back.
      yield* events
        .publish(
          SessionEvent.ImageEditResult,
          {
            sessionID: row.session_id,
            timestamp: DateTime.nowUnsafe(),
            message: { ...message, time: { created: DateTime.nowUnsafe() } },
          },
          {
            id: EventV2.ID.make(`evt_image_edit_${id}`),
            commit: () =>
              Effect.gen(function* () {
                const session = yield* store.get(message.sessionID)
                const scope =
                  session &&
                  JSON.stringify([session.location.directory, session.location.workspaceID, "session", session.id])
                if (!session || scope !== row.scope || session.approvalMode === "plan" || session.revert)
                  return yield* Effect.die("Image edit publication target is not writable")
                const claimed = yield* db
                  .update(MaskedImageEditTable)
                  .set({ published: 1 })
                  .where(and(eq(MaskedImageEditTable.id, id), eq(MaskedImageEditTable.published, 0)))
                  .returning({ id: MaskedImageEditTable.id })
                  .get()
                  .pipe(Effect.orDie)
                if (!claimed) return yield* Effect.die("Image edit publication already claimed")
              }),
          },
        )
        .pipe(Effect.catchCause(() => Effect.void))
      const committed = yield* read(id)
      if (!committed?.published) return
      const stored = yield* store.message(message.id)
      return stored?.sessionID === row.session_id &&
        stored.message.type === "image-edit-result" &&
        stored.message.editID === id
        ? message.id
        : undefined
    })

    // Recovery consumes receipts only. Reservations without a receipt are never dispatched again.
    yield* Effect.gen(function* () {
      const pending = yield* db
        .select({ id: MaskedImageEditTable.id })
        .from(MaskedImageEditTable)
        .where(
          and(
            eq(MaskedImageEditTable.published, 0),
            isNotNull(MaskedImageEditTable.result),
            isNotNull(MaskedImageEditTable.message),
          ),
        )
        .all()
        .pipe(Effect.orDie)
      yield* Effect.forEach(pending, (row) => publish(row.id), { discard: true })
    }).pipe(
      Effect.catchCause((cause) => Effect.logError("Image edit publication recovery failed", cause)),
      Effect.repeat(Schedule.spaced("1 second")),
      Effect.forkScoped,
    )

    return Service.of({ publish, fork: (task) => Effect.forkIn(task, scope, { startImmediately: true }) })
  }),
)

export const node = makeGlobalNode({
  service: Service,
  layer,
  deps: [Database.node, EventV2.node, SessionStore.node, SessionProjector.node],
})
