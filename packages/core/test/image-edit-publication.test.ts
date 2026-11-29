import { describe, expect } from "bun:test"
import { asc, eq } from "drizzle-orm"
import { DateTime, Deferred, Effect, Fiber, Schema } from "effect"
import { Database } from "@opencode-ai/core/database/database"
import { AppNodeBuilder } from "@opencode-ai/core/effect/app-node-builder"
import { LayerNode } from "@opencode-ai/core/effect/layer-node"
import { ImageEditPublication } from "@opencode-ai/core/image-edit-publication"
import { EventV2 } from "@opencode-ai/core/event"
import { Project } from "@opencode-ai/core/project"
import { ProjectTable } from "@opencode-ai/core/project/sql"
import { AbsolutePath } from "@opencode-ai/core/schema"
import { SessionEvent } from "@opencode-ai/core/session/event"
import { SessionHistory } from "@opencode-ai/core/session/history"
import { SessionMessage } from "@opencode-ai/core/session/message"
import { SessionSchema } from "@opencode-ai/core/session/schema"
import {
  MaskedImageEditTable,
  SessionInputTable,
  SessionMessageTable,
  SessionTable,
} from "@opencode-ai/core/session/sql"
import { testEffect } from "./lib/effect"

const it = testEffect(AppNodeBuilder.build(LayerNode.group([Database.node, EventV2.node, ImageEditPublication.node])))
const sessionID = SessionSchema.ID.make("ses_image_publication")
const data = "verified-png-receipt"

const seed = Effect.gen(function* () {
  const database = yield* Database.Service
  yield* database.db
    .insert(ProjectTable)
    .values({ id: Project.ID.global, worktree: AbsolutePath.make("/project"), sandboxes: [] })
    .run()
  yield* database.db
    .insert(SessionTable)
    .values({
      id: sessionID,
      project_id: Project.ID.global,
      slug: "test",
      directory: "/project",
      title: "test",
      version: "test",
    })
    .run()
})

const outbox = Effect.fnUntraced(function* (id: string, messageID: string) {
  const database = yield* Database.Service
  yield* database.db
    .insert(MaskedImageEditTable)
    .values({
      id,
      session_id: sessionID,
      scope: JSON.stringify(["/project", undefined, "session", sessionID]),
      fingerprint: id,
      result: { mime: "image/png", data },
      message: Schema.encodeSync(SessionMessage.ImageEditResult)({
        id: SessionMessage.ID.make(messageID),
        type: "image-edit-result",
        sessionID,
        editID: id,
        source: { type: "upload", digest: "0".repeat(64) },
        prompt: id,
        time: { created: DateTime.makeUnsafe(1) },
      }),
    })
    .run()
})

describe("image edit publication", () => {
  it.effect("continues admitted work after the HTTP waiter is interrupted", () =>
    Effect.gen(function* () {
      const publication = yield* ImageEditPublication.Service
      const started = yield* Deferred.make<void>()
      const release = yield* Deferred.make<void>()
      const completed = yield* Deferred.make<void>()
      const task = yield* publication.fork(
        Effect.gen(function* () {
          yield* Deferred.succeed(started, undefined)
          yield* Deferred.await(release)
          yield* Deferred.succeed(completed, undefined)
        }),
      )
      const waiter = yield* Effect.forkScoped(Fiber.join(task))
      yield* Deferred.await(started)
      yield* Fiber.interrupt(waiter)
      yield* Deferred.succeed(release, undefined)
      yield* Deferred.await(completed)
      yield* Fiber.join(task)
    }),
  )
  it.effect("claims concurrent consumers once and excludes display messages from model history", () =>
    Effect.gen(function* () {
      yield* seed
      const database = yield* Database.Service
      const publication = yield* ImageEditPublication.Service
      const events = yield* EventV2.Service
      const id = crypto.randomUUID()
      yield* events.publish(SessionEvent.Prompted, {
        sessionID,
        messageID: SessionMessage.ID.make("msg_user"),
        timestamp: DateTime.makeUnsafe(0),
        prompt: { text: "unchanged model context" },
        delivery: "steer",
      })
      const before = yield* SessionHistory.load(database.db, sessionID)
      const inputs = yield* database.db.select().from(SessionInputTable).all()
      yield* outbox(id, "msg_result")
      expect(
        yield* Effect.all([publication.publish(id), publication.publish(id)], { concurrency: "unbounded" }),
      ).toEqual([SessionMessage.ID.make("msg_result"), SessionMessage.ID.make("msg_result")])
      expect(yield* publication.publish(id)).toBe(SessionMessage.ID.make("msg_result"))
      expect(yield* SessionHistory.load(database.db, sessionID)).toEqual(before)
      expect((yield* database.db.select().from(SessionMessageTable).all()).map((row) => row.type).sort()).toEqual([
        "image-edit-result",
        "user",
      ])
      expect(yield* database.db.select().from(SessionInputTable).all()).toEqual(inputs)
      expect((yield* database.db.select().from(MaskedImageEditTable).get())?.published).toBe(1)
    }),
  )

  it.effect("keeps a receipt pending while read-only and appends by commit order, not reserved ID", () =>
    Effect.gen(function* () {
      yield* seed
      const database = yield* Database.Service
      const publication = yield* ImageEditPublication.Service
      const first = crypto.randomUUID()
      const second = crypto.randomUUID()
      yield* outbox(first, "msg_z")
      yield* outbox(second, "msg_a")
      yield* database.db
        .update(SessionTable)
        .set({ metadata: { scheduledApprovalMode: "plan" } })
        .where(eq(SessionTable.id, sessionID))
        .run()
      expect(yield* publication.publish(first)).toBeUndefined()
      expect(yield* database.db.select().from(SessionMessageTable).all()).toEqual([])
      yield* database.db.update(SessionTable).set({ metadata: {} }).where(eq(SessionTable.id, sessionID)).run()
      expect(yield* publication.publish(second)).toBe(SessionMessage.ID.make("msg_a"))
      expect(yield* publication.publish(first)).toBe(SessionMessage.ID.make("msg_z"))
      expect(
        (yield* database.db.select().from(SessionMessageTable).orderBy(asc(SessionMessageTable.seq)).all()).map(
          (row) => row.id,
        ),
      ).toEqual([SessionMessage.ID.make("msg_a"), SessionMessage.ID.make("msg_z")])
    }),
  )

  it.effect("replays a display event without recreating local publication claims", () =>
    Effect.gen(function* () {
      yield* seed
      const database = yield* Database.Service
      const events = yield* EventV2.Service
      const id = crypto.randomUUID()
      const message = SessionMessage.ImageEditResult.make({
        id: SessionMessage.ID.make("msg_replayed"),
        type: "image-edit-result",
        sessionID,
        editID: id,
        prompt: "Replayed display only",
        source: { type: "upload", digest: "0".repeat(64) },
        time: { created: DateTime.makeUnsafe(1) },
      })
      const event = {
        id: EventV2.ID.make(`evt_image_edit_${id}`),
        type: EventV2.versionedType(SessionEvent.ImageEditResult.type, 1),
        aggregateID: sessionID,
        seq: 0,
        data: Schema.encodeSync(SessionEvent.ImageEditResult.data)({
          sessionID,
          timestamp: DateTime.makeUnsafe(1),
          message,
        }),
      }
      yield* events.replay(event)
      yield* events.replay(event)
      expect((yield* database.db.select().from(SessionMessageTable).all()).map((row) => row.id)).toEqual([message.id])
      expect(yield* database.db.select().from(MaskedImageEditTable).all()).toEqual([])
      expect(yield* database.db.select().from(SessionInputTable).all()).toEqual([])
    }),
  )

  it.effect("does not mistake a conflicting event ID for a published image", () =>
    Effect.gen(function* () {
      yield* seed
      const database = yield* Database.Service
      const events = yield* EventV2.Service
      const publication = yield* ImageEditPublication.Service
      const id = crypto.randomUUID()
      yield* events.publish(
        SessionEvent.Prompted,
        {
          sessionID,
          messageID: SessionMessage.ID.make("msg_user"),
          timestamp: DateTime.makeUnsafe(0),
          prompt: { text: "Unrelated event occupying the identity" },
          delivery: "steer",
        },
        { id: EventV2.ID.make(`evt_image_edit_${id}`) },
      )
      yield* outbox(id, "msg_result")
      expect(yield* publication.publish(id)).toBeUndefined()
      expect((yield* database.db.select().from(MaskedImageEditTable).get())?.published).toBe(0)
      expect((yield* database.db.select().from(SessionMessageTable).all()).map((row) => row.type)).toEqual(["user"])
    }),
  )

  it.effect("never invents a result for a reservation, and deletion cascades pending receipts", () =>
    Effect.gen(function* () {
      yield* seed
      const database = yield* Database.Service
      const publication = yield* ImageEditPublication.Service
      const id = crypto.randomUUID()
      yield* database.db
        .insert(MaskedImageEditTable)
        .values({ id, session_id: sessionID, scope: "reservation", fingerprint: id })
        .run()
      expect(yield* publication.publish(id)).toBeUndefined()
      expect((yield* database.db.select().from(MaskedImageEditTable).get())?.result).toBeNull()
      yield* outbox(crypto.randomUUID(), "msg_pending")
      yield* database.db.delete(SessionTable).where(eq(SessionTable.id, sessionID)).run()
      expect(yield* database.db.select().from(MaskedImageEditTable).all()).toEqual([])
      expect(yield* database.db.select().from(SessionMessageTable).all()).toEqual([])
    }),
  )

  it.effect("does not publish after target ownership changes or while a revert is staged", () =>
    Effect.gen(function* () {
      yield* seed
      const database = yield* Database.Service
      const publication = yield* ImageEditPublication.Service
      const id = crypto.randomUUID()
      yield* outbox(id, "msg_result")
      yield* database.db.update(SessionTable).set({ directory: "/other" }).where(eq(SessionTable.id, sessionID)).run()
      expect(yield* publication.publish(id)).toBeUndefined()
      yield* database.db
        .update(SessionTable)
        .set({ directory: "/project", revert: { messageID: SessionMessage.ID.make("msg_boundary") } })
        .where(eq(SessionTable.id, sessionID))
        .run()
      expect(yield* publication.publish(id)).toBeUndefined()
      expect(yield* database.db.select().from(SessionMessageTable).all()).toEqual([])
      expect((yield* database.db.select().from(MaskedImageEditTable).get())?.published).toBe(0)
      yield* database.db.update(SessionTable).set({ revert: null }).where(eq(SessionTable.id, sessionID)).run()
      expect(yield* publication.publish(id)).toBe(SessionMessage.ID.make("msg_result"))
    }),
  )
})
