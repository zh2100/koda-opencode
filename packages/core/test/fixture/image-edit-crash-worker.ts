import { eq } from "drizzle-orm"
import { DateTime, Effect, Schema } from "effect"
import { Database } from "@opencode-ai/core/database/database"
import { AppNodeBuilder } from "@opencode-ai/core/effect/app-node-builder"
import { LayerNode } from "@opencode-ai/core/effect/layer-node"
import { ImageEditPublication } from "@opencode-ai/core/image-edit-publication"
import { Project } from "@opencode-ai/core/project"
import { ProjectTable } from "@opencode-ai/core/project/sql"
import { AbsolutePath } from "@opencode-ai/core/schema"
import { SessionMessage } from "@opencode-ai/core/session/message"
import { SessionSchema } from "@opencode-ai/core/session/schema"
import {
  MaskedImageEditTable,
  SessionInputTable,
  SessionMessageTable,
  SessionTable,
} from "@opencode-ai/core/session/sql"

const filename = process.argv[2]
const mode = process.argv[3]
const marker = process.argv[4]
const id = process.argv[5]
if (!filename || !marker || !id || !["reservation", "receipt", "published", "recover"].includes(mode ?? ""))
  throw new Error("Expected isolated database, mode, marker and edit ID")
if (!process.env.OPENCODE_TEST_ROOT) throw new Error("Isolated preload is required")
const sessionID = SessionSchema.ID.make("ses_process_crash")
const messageID = SessionMessage.ID.make("msg_process_crash_result")
const data = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4nGOoDrD5Xx1gwwAAD8gDDo+nAZMAAAAASUVORK5CYII="
await Effect.runPromise(
  Effect.scoped(
    Effect.gen(function* () {
      const database = yield* Database.Service
      const publication = yield* ImageEditPublication.Service
      if (mode !== "recover") {
        yield* database.db
          .insert(ProjectTable)
          .values({
            id: Project.ID.global,
            worktree: AbsolutePath.make("/project"),
            sandboxes: [],
          })
          .run()
        yield* database.db
          .insert(SessionTable)
          .values({
            id: sessionID,
            project_id: Project.ID.global,
            slug: "crash",
            directory: "/project",
            title: "Synthetic process crash",
            version: "test",
            metadata: mode === "receipt" ? { scheduledApprovalMode: "plan" } : {},
          })
          .run()
        yield* database.db
          .insert(MaskedImageEditTable)
          .values({
            id,
            session_id: sessionID,
            scope: JSON.stringify(["/project", undefined, "session", sessionID]),
            fingerprint: id,
            ...(mode === "reservation"
              ? {}
              : {
                  result: { mime: "image/png", data },
                  message: Schema.encodeSync(SessionMessage.ImageEditResult)({
                    id: messageID,
                    type: "image-edit-result",
                    sessionID,
                    editID: id,
                    prompt: "Synthetic crash boundary",
                    source: { type: "upload", digest: "0".repeat(64) },
                    time: { created: DateTime.nowUnsafe() },
                  }),
                }),
          })
          .run()
        if (mode === "published") {
          const committed = yield* publication.publish(id)
          if (committed !== messageID) return yield* Effect.die("Publication did not commit")
        }
        // Marker acknowledges the durable boundary, not an HTTP success response.
        yield* Effect.promise(() => Bun.write(marker, JSON.stringify({ mode, id, messageID })))
        return yield* Effect.never
      }
      yield* database.db.update(SessionTable).set({ metadata: {} }).where(eq(SessionTable.id, sessionID)).run()
      yield* Effect.sleep("1500 millis")
      const row = yield* database.db.select().from(MaskedImageEditTable).where(eq(MaskedImageEditTable.id, id)).get()
      const messages = yield* database.db.select().from(SessionMessageTable).all()
      const inputs = yield* database.db.select().from(SessionInputTable).all()
      yield* Effect.promise(() => Bun.write(marker, JSON.stringify({ row, messages, inputs })))
    }).pipe(
      Effect.provide(
        AppNodeBuilder.build(LayerNode.group([Database.node, ImageEditPublication.node]), [
          [Database.node, Database.layerFromPath(filename)],
        ]),
      ),
    ),
  ),
)
