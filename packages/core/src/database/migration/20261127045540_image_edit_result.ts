import { Effect } from "effect"
import type { DatabaseMigration } from "../migration"

export default {
  id: "20261127045540_image_edit_result",
  up(tx) {
    return Effect.gen(function* () {
      yield* tx.run(`ALTER TABLE \`masked_image_edit\` ADD \`message\` text;`)
      yield* tx.run(`ALTER TABLE \`masked_image_edit\` ADD \`published\` integer DEFAULT 0 NOT NULL;`)
      yield* tx.run(`ALTER TABLE \`masked_image_edit\` ADD \`failure\` text;`)
    })
  },
} satisfies DatabaseMigration.Migration
