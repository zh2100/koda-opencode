// Apply only to a disposable checkout of the matching official CLI. Fail on
// drift, including ambiguous insertion points, before changing the checkout.
import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync, copyFileSync } from 'node:fs'
import { join, resolve, relative } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = resolve(process.argv[2])
const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8' }).trim()
if (git('rev-parse', 'HEAD') !== 'e78283a2217c8c7501c5b45a4687ab1781f8e8c2') throw Error('Expected official v2.6.7')
const src = join(root, 'packages/core/src')
const files = new Map()
function edit(file, changes, imports = '') {
  const path = join(src, file + '.ts')
  const source = 'HEAD:' + relative(root, path).replaceAll('\\', '/')
  let text = execFileSync('git', ['-C', root, 'show', source], {encoding:'utf8'}).replaceAll('\r\n', '\n')
  if (readFileSync(path, 'utf8').replaceAll('\r\n', '\n') !== text && !process.argv.includes('--refresh-disposable')) throw Error(`Modified source: ${file}`)
  for (const [from, to] of changes) {
    if (text.split(from).length !== 2) throw Error(`Unexpected ${file}: ${from}`)
    text = text.replace(from, () => to)
  }
  const prefix = file.startsWith('..') ? '' : `import * as Ultra from "${'../'.repeat(file.split('/').length - 1) || './'}koda-ultra.js"\n`
  files.set(path, prefix + imports + text)
}
edit('../../schema/src/model', [['    speed: Speed.pipe(optional),', '    kodaUltra: Schema.String.pipe(optional),\n    speed: Speed.pipe(optional),']])
edit('../../schema/src/session-event', [
  ['export const UsageUpdated = Event.ephemeral({', `export const UltraUnavailable = Event.ephemeral({
  type: "session.ultra.unavailable",
  schema: { ...Base, reason: Schema.Literals(["delivery", "tool"]) },
})

export const UsageUpdated = Event.ephemeral({`],
  ['  UsageUpdated,\n  Deleted,', '  UsageUpdated,\n  UltraUnavailable,\n  Deleted,'],
])
edit('../../server/src/process', [
  ['const context = yield* Layer.buildWithScope(', `if (lifecycle && hostname === "127.0.0.1") Ultra.activate()
    const context = yield* Layer.buildWithScope(`],
  // packages/server/src/process.ts normally forks the sweep. During an
  // Ultra restart, finish accounting before publishing the application.
  ['yield* Context.get(context, SessionRestart.Service).resumeSuspendedSessions.pipe(', `const sweep = Context.get(context, SessionRestart.Service).resumeSuspendedSessions
  if (Ultra.recovering()) {
    yield* sweep.pipe(Effect.provideContext(context), withoutParentSpan)
    Ultra.recovered()
    return
  }
  yield* sweep.pipe(`],
], 'import * as Ultra from "@opencode/core/koda-ultra"\n')
edit('../../server/src/handlers/session', [
  ['"session.synthetic",\n        Effect.fnUntraced(function* (ctx) {', `"session.synthetic",
        Effect.fnUntraced(function* (ctx) {
          if (Ultra.closed(yield* requireSession(ctx.params.sessionID)))
            return yield* closedSession(new Session.ClosedError({ sessionID: ctx.params.sessionID }))`],
], 'import * as Ultra from "@opencode/core/koda-ultra"\n')
edit('model-resolver', [
  ['readonly ref: Ref\n  /** The stored credential', 'readonly ref: Ref\n  readonly kodaUltra?: string\n  /** The stored credential'],
  ['credentialID,\n        capabilities: selected.capabilities,', 'credentialID,\n        kodaUltra: selected.experimental?.kodaUltra,\n        capabilities: selected.capabilities,'],
])
edit('model', [
  ['const merged = new WeakMap<Info,', 'let merged = new WeakMap<Info,'],
  ['let cached:', 'let offering = Ultra.offers()\n    let cached:'],
  ['if (cached?.data === data) return cached', `if (offering !== Ultra.offers()) {
          offering = Ultra.offers()
          cached = undefined
          merged = new WeakMap()
        }
        if (cached?.data === data) return cached`],
  ['const value = {\n                    ...model,', 'const value = Ultra.catalog({\n                    ...model,'],
  ['} satisfies Info\n                  merged.set', '} satisfies Info)\n                  merged.set'],
])
edit('session/session', [
  // Use Core's closed-worker response for all public input, including
  // resume, skills and compaction. Keep the marker on metadata replacement.
  ['export const requireOpen = (session: SessionSchema.Info) =>', 'export const requireOpen = (session: SessionSchema.Info, assignment?: string) =>\n  Ultra.closed(session, assignment) ||'],
  ['yield* requireOpen(session)\n          const messageID', 'yield* requireOpen(session, yield* Ultra.Assignment)\n          const messageID'],
  ['yield* get(sessionID)\n    yield* bus.publish(SessionEvent.MetadataUpdated, { sessionID, metadata: input.metadata })', `const current = yield* get(sessionID)
    const metadata = Ultra.orphan(current) || Ultra.child(sessionID) ? { ...input.metadata, kodaReadOnlyV1: true } : input.metadata
    yield* bus.publish(SessionEvent.MetadataUpdated, { sessionID, metadata })`],
  ['const admission = yield* SessionInbox.Service', 'const admission = yield* SessionInbox.Service\n  const jobs = yield* Job.Service'],
  ['yield* bus.publish(SessionEvent.AgentSelected,', 'Ultra.revoke(sessionID, true)\n    yield* bus.publish(SessionEvent.AgentSelected,'],
  ['yield* bus.publish(SessionEvent.ModelSelected,', 'Ultra.revoke(sessionID, input.model.variant !== "koda-ultra" || session.model?.providerID !== input.model.providerID || session.model.id !== input.model.id)\n    yield* bus.publish(SessionEvent.ModelSelected,'],
  ['  })\n  const switchModel =', '  }, (effect, id) => admission.serialized(id, effect))\n  const switchModel ='],
  ['  })\n  const mutatePending =', '  }, (effect, id) => admission.serialized(id, effect))\n  const mutatePending ='],
  ['mutation({ sessionID, id: inboxID }).pipe(', `Effect.gen(function* () {
      if (Ultra.closed(yield* get(sessionID))) return yield* new InboxConflictError({ sessionID, inboxID })
      return yield* mutation({ sessionID, id: inboxID })
    }).pipe(`],
  ['const item = yield* restore(SessionPrompt.prepare({ session, messageID, input }))', `const metadata = input.metadata && { ...input.metadata }
              const revision = Ultra.revision(sessionID)
              const proof = metadata?.kodaMove
              if (metadata) delete metadata.kodaMove
              let choice: ReturnType<typeof Ultra.accept>
              if (metadata) delete metadata.kodaUltraUnavailable
              if (Ultra.managed() && metadata && (typeof metadata.kodaAdmission === "string" ||
                  (metadata.model as { variant?: string } | undefined)?.variant === "koda-ultra")) {
                // SessionPrompt.prepare normally waits for these plugins, but
                // admission needs their final model snapshot one step earlier.
                yield* restore(Plugin.awaitActivation)
                const catalog = yield* Catalog.Service
                const models = yield* catalog.available()
                choice = Ultra.accept(session, messageID, metadata, models)
                const requested = metadata.model as { providerID?: string; modelID?: string; variant?: string } | undefined
                if (!choice && requested?.variant === "koda-ultra" && models.some(m =>
                    m.providerID === requested.providerID && m.id === requested.modelID && m.experimental?.kodaUltra))
                  metadata.kodaUltraUnavailable = true
              } else if (metadata) {
                delete metadata.kodaAdmission
                delete metadata.kodaQueuedEffort
              }
              const move = !choice && metadata ? Ultra.prepareMove(session, messageID, input.delivery ?? "steer", metadata, proof) : undefined
              const item = yield* restore(SessionPrompt.prepare({ session, messageID, input: { ...input, metadata } }))`],
  ['return yield* admission.admit({', `return yield* admission.serialized(sessionID, Effect.gen(function* () {
              const duplicate = yield* admission.reconcile({ id: messageID, sessionID, type: "user", delivery: item.delivery })
              if (duplicate) return duplicate
              if ((move || choice) && (item.delivery !== (input.delivery ?? "steer") || revision !== Ultra.revision(sessionID)))
                return yield* new SessionInbox.LifecycleConflict({ id: messageID })
              if (Ultra.conflicts(sessionID, messageID, proof, move)) return yield* new SessionInbox.LifecycleConflict({ id: messageID })
              if (Ultra.closed(yield* get(sessionID), yield* Ultra.Assignment) || (move && !Ultra.beginMove(move)))
                return yield* new SessionInbox.LifecycleConflict({ id: messageID })
              const accepted = yield* admission.admit({`],
  ['wake: input.resume === false ? undefined : true,\n              })', `wake: input.resume === false ? undefined : true,
              }).pipe(Effect.onExit(exit => Effect.sync(() => {
                if (move && exit._tag === "Failure") Ultra.abandonMove(move)
              })))
              if (move?.delivery === "steer") {
                const inboxID = SessionMessage.ID.make(move.original)
                const old = yield* SessionInbox.find(database.db, inboxID)
                if (old?.sessionID === sessionID) yield* bus.publish(SessionEvent.InboxCancelled, { sessionID, inboxID })
              }
              if (move) Ultra.stageMove(move)
              else Ultra.bind(session, messageID, item.delivery === "queue", choice)
              return accepted
              }))`],
  ['Effect.uninterruptible(execution.interrupt(sessionID, options)),', `Effect.uninterruptible(Effect.gen(function* () {
          const children = yield* admission.serialized(sessionID, Effect.gen(function* () {
            const ids = Ultra.stop(sessionID)
            yield* admission.discardMuted(sessionID, Ultra.mutedNotices(sessionID).get(sessionID) ?? [])
            return ids
          }))
          const interrupted = yield* execution.interrupt(sessionID, Ultra.child(sessionID) ? { resume: false } : options)
          yield* Effect.forEach(children, id => jobs.cancel(id, { quiet: true }), { discard: true })
          return interrupted || children.length > 0
        })),`],
], 'import { Job } from "../job.js"\nimport { Model as Catalog } from "../model.js"\nimport { Plugin } from "../plugin/service.js"\n')
edit('session/synthetic', [
  ['yield* get\n    const id = input.id ?? SessionMessage.ID.create()', `const session = yield* get
    const id = input.id ?? SessionMessage.ID.create()
    if (Ultra.closed(session)) return yield* new SyntheticConflictError({ sessionID, inputID: id })`],
])
edit('session/move', [
  ['const destination = yield* resolveDestination(session, input)', `if (Ultra.closed(session)) return yield* new DestinationUnavailableError({ directory: input.directory })
        const destination = yield* resolveDestination(session, input)`],
])
// Report only actual deliveries (including a steer joining a just-promoted queue).
edit('session/inbox', [
  ['    serialized,\n    promote,', `    serialized,
    discardMuted: (sessionID: SessionSchema.ID, notices: SessionMessage.ID[]) => Effect.gen(function* () {
      for (const inboxID of notices) {
        const item = yield* find(db, inboxID)
        if (item?.sessionID === sessionID && item.type === "synthetic")
          yield* bus.publish(SessionEvent.InboxCancelled, { sessionID, inboxID })
      }
    }),
    promote,`],
  // The client still deletes the original after an immediate edit. Acknowledge
  // that delete even if the replacement already consumed it under the lock.
  ['bus.publish(SessionEvent.InboxCancelled, {\n        sessionID: input.sessionID,\n        inboxID: input.id,\n      }),', `Effect.gen(function* () {
        if (Ultra.retired(input.sessionID, input.id) && !(yield* find(db, input.id))) return
        yield* bus.publish(SessionEvent.InboxCancelled, {
          sessionID: input.sessionID,
          inboxID: input.id,
        })
        Ultra.cancel(input.sessionID, input.id)
      }),`],
  // If delivery wins the race with the client's DELETE, discard the other
  // half of the rewrite before it can become a second user turn.
  ['const promoted = yield* publish(db, bus, sessionID, next.items)', `for (const item of next.items) {
      const other = Ultra.paired(sessionID, item.id)
      if (!other) continue
      const inboxID = SessionMessage.ID.make(other)
      const peer = yield* find(db, inboxID)
      if (peer?.sessionID === sessionID) yield* bus.publish(SessionEvent.InboxCancelled, { sessionID, inboxID })
      Ultra.cancel(sessionID, other)
    }
    const promoted = yield* publish(db, bus, sessionID, next.items)`],
  ['bus.publish(\n        SessionEvent.InboxDeliveryChanged,', `Effect.suspend(() => Ultra.paired(input.sessionID, input.id)
        ? Effect.fail(new LifecycleConflict({ id: input.id }))
        : bus.publish(
        SessionEvent.InboxDeliveryChanged,`],
  ['{ commit: () => SessionDoorbell.ring(db, input.sessionID) },\n      ),', '{ commit: () => SessionDoorbell.ring(db, input.sessionID) },\n      ).pipe(Effect.tap(() => Effect.sync(() => Ultra.steer(input.sessionID, input.id))))),'],
  ['readonly type: "user" | "synthetic"\n  readonly delivery: Delivery\n}', 'readonly type: "user" | "synthetic"\n  readonly automation?: boolean\n  readonly requestedUltra?: boolean\n  readonly delivery: Delivery\n}'],
  ['return { id: row.id, type: row.type, delivery: row.delivery }', `const metadata = Ultra.managed() && row.type === "user" ? decodeStoredUser(row.payload).metadata : undefined
  return { id: row.id, type: row.type, delivery: row.delivery,
    requestedUltra: metadata?.kodaQueuedEffort === "Ultra" || metadata?.kodaUltraUnavailable === true,
    automation: row.type === "synthetic" && decodeSynthetic(row.payload).metadata?.source === "automation" }`],
  ['const promote = Effect.fn("SessionInbox.promote")((sessionID: SessionSchema.ID, scope: Promotable) =>\n    serialized(sessionID, promoteUnlocked(db, bus, sessionID, scope)),', `const promote = Effect.fn("SessionInbox.promote")((sessionID: SessionSchema.ID, scope: Promotable, apply?: (items: Prompt[]) => Effect.Effect<void>) =>
    serialized(sessionID, Effect.gen(function* () {
      const delivered: Prompt[] = []
      const count = yield* promoteUnlocked(db, bus, sessionID, scope, delivered)
      if (apply && delivered.length) yield* apply(delivered)
      return count
    })),`],
  ['const promoteUnlocked = (db: DatabaseService, bus: Bus.Interface, sessionID: SessionSchema.ID, scope: Promotable) =>', 'const promoteUnlocked = (db: DatabaseService, bus: Bus.Interface, sessionID: SessionSchema.ID, scope: Promotable, delivered?: Prompt[]) =>'],
  ['const promoted = yield* publish(db, bus, sessionID, next.items)', 'const promoted = yield* publish(db, bus, sessionID, next.items)\n    delivered?.push(...next.items)'],
  ['return promoted + (joined._tag === "Promote" ? yield* publish(db, bus, sessionID, joined.items) : 0)', `if (joined._tag !== "Promote") return promoted
    const count = yield* publish(db, bus, sessionID, joined.items)
    delivered?.push(...joined.items)
    return promoted + count`],
])
edit('session/runner/llm', [
  ['const context = yield* SessionContext.Service', 'const context = yield* SessionContext.Service\n    const catalog = yield* Catalog.Service'],
  ['const selected = yield* prepareContext(sessionID)', 'let selected = yield* prepareContext(sessionID)'],
  ['const checkedEstimate = SessionCompaction.estimatePrompt(checked)', `if (Ultra.stopped(sessionID) || Ultra.silent(sessionID)) return yield* Effect.interrupt
        const checkedEstimate = SessionCompaction.estimatePrompt(checked)`],
  ['const activeCwd = yield* cwd.current(sessionID)', `if (loaded.tools.ultra && !prepared.request.tools?.some(tool => tool.name === "subagent") &&
            Ultra.unavailable(sessionID, loaded.tools.generation))
          yield* bus.publish(SessionEvent.UltraUnavailable, { sessionID, reason: "tool" })
        const activeCwd = yield* cwd.current(sessionID)
        if (Ultra.stopped(sessionID) || Ultra.silent(sessionID)) return yield* Effect.interrupt`],
  ['entering && at._tag !== "Continue" ? promotable : "steer",', `entering && at._tag !== "Continue" ? promotable : "steer",
                  Ultra.managed() ? delivered => Effect.gen(function* () {
                    const current = yield* store.get(sessionID)
                    if (!current) return yield* Effect.interrupt
                    const model = Ultra.deliver(current, delivered, at._tag === "Fresh" || (at._tag === "BetweenTurns" && delivered[0]?.delivery === "queue"), yield* catalog.available())
                    if (delivered.some(item => item.automation)) Ultra.revoke(sessionID)
                    if (Ultra.stopped(sessionID)) return yield* Effect.interrupt
                    if (model) yield* bus.publish(SessionEvent.ModelSelected, { sessionID, model, previous: current.model })
                    if (delivered.findLast(item => item.type === "user")?.requestedUltra && !Ultra.activeGeneration(sessionID, Ultra.generation(sessionID)))
                      yield* bus.publish(SessionEvent.UltraUnavailable, { sessionID, reason: "delivery" })
                  }) : undefined,`],
  ['if (promoted === undefined) return undefined', `if (promoted === undefined) return undefined
                  if (Ultra.managed() && promoted > 0) selected = yield* prepareContext(sessionID)`],
  ['const stepLimitReached = loaded.agent.info.steps !== undefined && step >= loaded.agent.info.steps', `if (Ultra.stopped(sessionID)) return yield* Effect.interrupt
        const limit = Ultra.request(sessionID, loaded.session, loaded.model.ref, loaded.model.kodaUltra, loaded.agent.info)
        if (limit === "exhausted") return yield* new StepFailedError({ error: { type: "aborted", message: "Read-only subtask stopped or step allowance exhausted" } })
        const stepLimitReached = limit || (loaded.agent.info.steps !== undefined && step >= loaded.agent.info.steps)`],
  ['retry: (cause, error, proposed) =>\n              retry.decide({', `retry: (cause, error, proposed) => Ultra.controlled(loaded.session) ? Effect.succeed({ retry: false as const }) :
              retry.decide({`],
  ['            recoverContinuation,', '            recoverContinuation: recoverContinuation && !Ultra.controlled(loaded.session),'],
  ['              recoverOverflow\n', '              recoverOverflow && !Ultra.controlled(loaded.session)\n'],
  ['if (mediaRecoveries <= 0) return false', 'if (Ultra.controlled(loaded.session) || mediaRecoveries <= 0) return false'],
  ['if (!recoverSignature) return false', 'if (Ultra.controlled(loaded.session) || !recoverSignature) return false'],
  ['const continuing = yield* runStep(next.context, step, input.interruption, input.stopReason)', `const continuing = yield* runStep(next.context, step, input.interruption, input.stopReason).pipe(
          Effect.onExit(exit => Effect.sync(() => {
            if (exit._tag === "Failure") Ultra.failure(sessionID)
            else if (!exit.value) Ultra.finish(sessionID)
          })),
        )`],
  ['    SessionContext.node,', '    SessionContext.node,\n    Catalog.node,'],
], 'import { Model as Catalog } from "../../model.js"\n')
// A worker has a fixed request allowance: no auxiliary summary requests,
// speculative compaction or automatic retries outside that allowance.
edit('session/compaction', [
  ['const held = precomputed.get(context.session.id)', `if (Ultra.child(context.session.id)) {
        if (trigger.reason === "auto") return { status: "skipped" }
        return yield* publish(trigger, { error: { type: "compaction.failed", message: "Read-only task cannot extend its context budget" } })
      }
      const held = precomputed.get(context.session.id)`],
  ['const context = yield* load\n', 'const context = yield* load\n      if (Ultra.controlled(context.session)) return\n'],
  ['if (filled(reply.text)) return reply', `if (filled(reply.text)) return reply
          if (Ultra.controlled(context.session)) return yield* Effect.fail<Failure>({
            error: { type: "compaction.failed", message: "Compaction summary did not match the required template" },
          })`],
  ['const tooLarge = cause.reason._tag === "PayloadTooLarge"', `if (Ultra.controlled(context.session)) {
          Ultra.failure(context.session.id)
          return yield* Effect.fail<Failure>({ error })
        }
        const tooLarge = cause.reason._tag === "PayloadTooLarge"`],
])
edit('session/runner/step', [
  ['const needsContinuation = !endsTurn && !input.lastStep && record.needsContinuation', `if (input.lastStep && Ultra.child(input.sessionID) &&
            (record.needsContinuation || !record.hasVisibleOutput || record.finish?.finish === "length"))
          return yield* new StepFailedError({ error: { type: "output-limit", message: "Read-only task reached its step limit without a final answer. Verify partial results directly." } })
        const needsContinuation = !endsTurn && !input.lastStep && record.needsContinuation`],
])
// packages/core/src/config.ts latest() picks one whole experimental object.
// Koda's inline image_generate setting must not mask a stricter file limit.
edit('session/subagent-depth', [
  ['const limit = Config.latest(yield* config.entries(), "experimental")?.subagent_depth ?? 2', `const entries = yield* config.entries()
  const configured = Config.latest(entries, "experimental")?.subagent_depth ?? 2
  const limit = Ultra.controlled(parent) ? entries.reduce((depth, entry) =>
    entry.type === "document" ? Math.min(depth, entry.info.experimental?.subagent_depth ?? depth) : depth, 1) : configured`],
])
edit('session/context', [
  ['if (session.location.directory !== location.directory', 'if (Ultra.held(sessionID) || Ultra.orphan(session)) return yield* Effect.interrupt\n      if (session.location.directory !== location.directory'],
  ['const full = fullCodeMode && Tool.codeModeAvailable(policy)', 'const full = !Ultra.controlled(session) && fullCodeMode && Tool.codeModeAvailable(policy)'],
  ['const tools = yield* registry.snapshot(policy, {', `const allowed = Ultra.eligible(session, agent.info, selected?.info) && delegate &&
        (yield* agents.list()).some(a => Ultra.worker(a) &&
          Permission.evaluate("subagent", a.id, agent.info.permissions, session.permissions ?? []).effect !== "deny")
      const tools = yield* registry.snapshot(policy, {
        ultra: Ultra.child(sessionID) ? "child" : Ultra.controlled(session) ? allowed ? "root" : "solo" : undefined,
        generation: Ultra.generation(sessionID),`],
])
edit('session/model-request', [
  ['toLLMMessages([message], input.model.ref,', `toLLMMessages([input.model.kodaUltra && message.type === "model-switched" ? Ultra.efforts(message) : message], input.model.ref,`],
  ['const system =\n        fullCodeMode', 'let system =\n        fullCodeMode'],
  ['const entries = Object.entries(shaped.options)', `if (kind === "primary" && input.webSocket === "session" && input.tools?.ultra === "root" &&
          input.agent === "build" && model.ref.variant === "koda-ultra" && hooked.get("subagent")?.name === "subagent" &&
          Ultra.authorized(session, input.tools.generation, model.ref, model.kodaUltra)) {
        system = [...system, SystemPart.make(Ultra.instructions)]
      } else if (input.tools?.ultra) {
        for (const [id, tool] of hooked) if (tool.name === "subagent") hooked.delete(id)
        if (kind === "primary" && input.webSocket === "session" && input.tools.ultra !== "child" && input.agent === "build")
          system = [...system, SystemPart.make(Ultra.review)]
      }
      const entries = Object.entries(shaped.options)`],
])
edit('tool', [
  ['export interface SnapshotOptions {', 'export interface SnapshotOptions {\n  readonly ultra?: "child" | "root" | "solo"\n  readonly generation?: string'],
  ['export interface Snapshot {', 'export interface Snapshot {\n  readonly ultra?: SnapshotOptions["ultra"]\n  readonly generation?: string'],
  ['const codeModeEnabled = codeModeAvailable(policy)', 'const codeModeEnabled = !options?.ultra && codeModeAvailable(policy)'],
  ['if (hidden?.has(name)) continue', 'if (options?.ultra && !Ultra.permitted(name, tool.execute, options.ultra)) continue\n            if (hidden?.has(name)) continue'],
  ['...(codemode === undefined ? {} : { codeModeCatalog: codemode.catalog }),', 'ultra: options?.ultra, generation: options?.generation,\n            ...(codemode === undefined ? {} : { codeModeCatalog: codemode.catalog }),'],
  ['const requested = input.definitions?.get(event.tool)', `if (Ultra.held(input.sessionID)) return yield* new Tool.Error({ message: "Session suspended for recovery" })
              if (options?.ultra && options.generation !== Ultra.generation(input.sessionID))
                return yield* new Tool.Error({ message: "This step was superseded" })
              if (options?.ultra === "root" && !Ultra.activeGeneration(input.sessionID, options.generation))
                return yield* new Tool.Error({ message: "The selection changed" })
              const requested = input.definitions?.get(event.tool)`],
  ['if (tool) return yield* executeTool(tool, name, event.input, context, reachable)', `if (tool) {
                const run = executeTool(tool, name, event.input, context, reachable)
                return yield* (options?.ultra === "root" && name === "subagent"
                  ? run.pipe(Effect.provideService(Ultra.Invocation, options.generation)) : run)
              }`],
])
// Koda images are served by the attached desktop (rune_mcp.rs). Pin calls to
// that registration: disconnect must not fall back to a configured MCP server.
edit('mcp/index', [
  ['export type Tool = McpClient.Tool & {', 'export type Tool = McpClient.Tool & { readonly attached?: boolean;'],
  ['tools.map((tool): Tool => ({ ...tool, server }))', 'tools.map((tool): Tool => ({ ...tool, server, attached: true }))'],
  ['readonly callTool: (input: {', 'readonly callTool: (input: {\n    readonly desktopTool?: Tool'],
  ['const client = attached.get(server)?.at(-1)', `const client = attached.get(server)?.at(-1)
          if (input.desktopTool && !client?.tools.includes(input.desktopTool))
            return yield* new ToolCallError({ server, tool: input.name, message: "Desktop image tool disconnected" })`],
])
edit('tool/mcp', [
  ['editor.add({', 'Ultra.register(editor, {'],
  ['sessionID: context.sessionID,', `sessionID: context.sessionID,
                        desktopTool: tool.attached && Ultra.controlledID(context.sessionID) ? tool : undefined,`],
  ['              })\n            }\n          })\n        }),', '              }, tool)\n            }\n          })\n        }),'],
])
for (const name of ['read','grep','glob','edit','write','patch','image-generate','video-generate','subagent']) {
  const changes = [
    ['editor.add({', 'Ultra.register(editor, {'],
  ]
  if (name === 'subagent') changes.push(
    ['const parent = yield* sessions', `if (Ultra.child(context.sessionID)) return yield* new ToolFailure({ message: "Read-only tasks cannot delegate" })
              const parent = yield* sessions`],
    ['yield* permission\n                .assert({', `const generation = yield* Ultra.Invocation
              const automatic = generation !== undefined
              if ((automatic || Ultra.controlled(parent)) && !Ultra.activeGeneration(parent.id, generation))
                return yield* new ToolFailure({ message: "This step cannot start a task" })
              if (automatic && (input.model || input.sessionID || !Ultra.worker(agent)))
                return yield* new ToolFailure({ message: "Ultra accepts new read-only Explore or General tasks on the same model only" })
              const prior = automatic && Ultra.priorCall(parent.id, context.id)
              if (prior) {
                if (prior.phase === "running") return backgroundResult(SessionSchema.ID.make(prior.work.child))
                return yield* new ToolFailure({ message: "This task has already been handled: " + prior.phase })
              }
              const decision = yield* permission
                .assertReviewed({`],
    ['.pipe(Effect.mapError((error) => new ToolFailure({ message: `Subagent denied: ${agent.id}`, error })))', `.pipe(Effect.mapError((error) => {
                  if (automatic && Ultra.activeGeneration(parent.id, generation)) Ultra.deny(parent.id)
                  return new ToolFailure({ message: \`Subagent denied: \${agent.id}\`, error })
                }))
              if (automatic) {
                const denied = () => new ToolFailure({ message: "Ultra permission, selection or task allowance is no longer available" })
                const check = { action: name, resources: [agent.id], ...Permission.invocation(context) }
                const recheck = decision === "ask" ? permission.assertNotDenied(check).pipe(Effect.mapError(denied)) :
                  permission.allows(check).pipe(Effect.mapError(denied), Effect.flatMap(ok => ok ? Effect.void : Effect.fail(denied())))
                const current = yield* sessions.get(parent.id).pipe(Effect.mapError(denied))
                const build = yield* agents.resolve(current.agent)
                const info = (yield* models.available()).find(m => m.id === current.model?.id && m.providerID === current.model.providerID)
                if (!generation || !build || !current.model || !Ultra.eligible(current, build, info) ||
                    Permission.evaluate(name, agent.id, build.permissions, current.permissions ?? []).effect === "deny" ||
                    (yield* SubagentDepth.reached(current, sessions, config).pipe(Effect.mapError(denied))) !== undefined) return yield* denied()
                yield* recheck
                const id = SessionSchema.ID.create()
                const job = Ultra.reserve(parent.id, generation, context.id, id, agent.id)
                if (!job) return yield* denied()
                if (job.work.child !== id) {
                  if (job.phase === "running") return backgroundResult(SessionSchema.ID.make(job.work.child))
                  return yield* new ToolFailure({ message: "This task has already been handled: " + job.phase })
                 }
                 const model = Model.Ref.make({ ...current.model, variant: Model.VariantID.make("xhigh") })
                 const marker = Ultra.workerMarker(id)
                 if (!marker) return yield* denied()
                 return yield* Effect.gen(function* () {
                   yield* sessions.create({ id, parentID: parent.id, title: input.description, agent: agent.id, model,
                     metadata: { ...current.metadata, kodaReadOnlyV1: true, kodaWorkerV1: marker! } }).pipe(Effect.mapError(denied))
                  yield* sessions.prompt({ sessionID: id, text: Ultra.assignmentPrefix + "\\n" + input.prompt, resume: false }).pipe(
                    Effect.provideService(Ultra.Assignment, id), Effect.mapError(denied))
                  yield* recheck
                  const latest = yield* sessions.get(parent.id).pipe(Effect.mapError(denied))
                  const latestAgent = yield* agents.resolve(latest.agent)
                  const live = (yield* models.available()).find(m => m.id === latest.model?.id && m.providerID === latest.model.providerID)
                  const worker = yield* agents.resolve(agent.id)
                  if (!worker || !Ultra.worker(worker) || worker.id !== agent.id ||
                    !latestAgent || !Ultra.eligible(latest, latestAgent, live, id) ||
                    Permission.evaluate(name, agent.id, latestAgent.permissions, latest.permissions ?? []).effect === "deny" ||
                    (yield* SubagentDepth.reached(latest, sessions, config).pipe(Effect.mapError(denied))) !== undefined) return yield* denied()
                  return yield* Effect.uninterruptible(Effect.gen(function* () {
                    if (!Ultra.start(id, generation)) return yield* denied()
                    yield* subagents.start({ kind: "subagent", parentSessionID: parent.id, childSessionID: id, agent: agent.name, description: input.description }).pipe(
                      Effect.onExit(exit => exit._tag === "Failure" ? Effect.sync(() => { Ultra.release(id, true); Ultra.settle(id, "error") }) : Effect.void))
                    if (Ultra.silent(id)) yield* jobs.cancel(id, { quiet: true })
                    else yield* context.progress({ sessionID: id, status: "running" })
                    return backgroundResult(id, flags.current().subagent_join.enabled)
                  }))
                }).pipe(Effect.ensuring(Effect.sync(() => Ultra.release(id))))
              }`],
  )
  edit('tool/plugin/' + name, changes)
}
edit('permission', [
  ['readonly assert: (input: AssertInput)', 'readonly assertReviewed: (input: AssertInput) => Effect.Effect<"allow" | "ask", Error | SessionErrors.NotFoundError>\n  readonly assert: (input: AssertInput)'],
  ['const assert = Effect.fn("Permission.assert")', 'const assertReviewed = Effect.fn("Permission.assert")'],
  ['if (result.effect === "allow") return\n', 'if (result.effect === "allow") return "allow" as const\n'],
  ['return yield* restore(Deferred.await(item.deferred)).pipe(', 'return yield* restore(Deferred.await(item.deferred)).pipe(\n              Effect.as("ask" as const),'],
  ['return Service.of({ ask, assert, assertNotDenied,', 'const assert = (input: AssertInput) => Effect.asVoid(assertReviewed(input))\n    return Service.of({ ask, assert, assertReviewed, assertNotDenied,'],
  ['const base = yield* configured(input.sessionID, input.agent)', `const base = yield* configured(input.sessionID, input.agent)
      const owner = Ultra.owner(input.sessionID)
      if (owner) {
        const parent = yield* configured(owner)
        const effect = PermissionPolicy.evaluateAll(parent, input.action, input.resources, options)
        if (effect !== "allow") return { effect: "deny" as const, policy: base }
      }`]])
edit('job', [
  ['type FinishResult = {', 'type FinishResult = {\n  terminalOwner?: true'],
  ['return [{ info: snapshot(next), done: job.done, scope: job.scope }, remaining]', 'return [{ terminalOwner: true, info: snapshot(next), done: job.done, scope: job.scope }, remaining]'],
  ['return [{ info: snapshot(next), done: job.done, scope: job.scope }, new Map(jobs).set(id, next)]', 'return [{ terminalOwner: true, info: snapshot(next), done: job.done, scope: job.scope }, new Map(jobs).set(id, next)]'],
  ['if (result.done && result.info) yield* updated(listed(result.info, active.recovery))', `if (result.terminalOwner && result.info && result.info.status !== "running") Ultra.settle(id, result.info.status)
    if (result.done && result.info) yield* updated(listed(result.info, active.recovery))`],
  ['if (result.generation) yield* consume(id, result.generation)', 'if (result.cancelled) Ultra.settle(id, "cancelled")\n    if (result.generation) yield* consume(id, result.generation)'],
])
edit('session/subagent-completion', [
  ['...(input.notificationID ? { id: input.notificationID } : {}),', '...(input.notificationID ? { id: Ultra.notice(recovery.childSessionID, input.notificationID) } : {}),'],
])
edit('session/execution/subagent-report', [
  ['export type Inbox = {', 'export type Inbox = {\n  readonly serialized: SessionInbox.Interface["serialized"]'],
  ['synthetic: (notice) =>\n            deps.inbox.admit({', `synthetic: (notice) => {
            const admit = deps.inbox.admit({`],
  ['              wake: true,\n            }),\n        },\n        deps.jobs,', `              wake: true,
            })
            const child = report.recovery.childSessionID
            return Ultra.child(child) ? deps.inbox.serialized(parentID,
              Effect.suspend(() => Ultra.silent(child) ? Effect.void : admit)) : admit
          },
        },
        deps.jobs,`],
  ['CodeModeAgents.isStopping(report.recovery.childSessionID) ||', 'Ultra.silent(report.recovery.childSessionID) ||\n      CodeModeAgents.isStopping(report.recovery.childSessionID) ||'],
  ['if (parent && !parent.revert && options?.poke !== false', 'if (!Ultra.silent(report.recovery.childSessionID) && parent && !parent.revert && options?.poke !== false'],
])
edit('session/execution', [
  ['const before = yield* jobs.currentGeneration(sessionID)', `if (Ultra.held(sessionID)) return "silenced" as const
          const before = yield* jobs.currentGeneration(sessionID)`],
  // packages/core/src/session/execution.ts treats an unlabelled interrupt
  // as shutdown and retains the claim. A storage fault must end this turn.
  ['const outcome = terminal(exit, reason)', `const outcome: ReturnType<typeof terminal> = Ultra.held(sessionID)
              ? { type: "failed", error: { type: "aborted", message: "Koda Ultra storage unavailable. Task stopped; check partial results before continuing." } }
              : terminal(exit, reason)`],
])
edit('session/execution/restart', [
  // Build the restricted set before serving any requests. With missing
  // accounting we cannot tell an old manual child from a pre-marker worker,
  // or safely resume a partially rewritten queue. Leave those rows untouched.
  // Use Core's existing KV schema (packages/core/src/kv/sql.ts). The marker
  // survives removal of ultra-v1. Legacy evidence can only disable delegation.
  ['return Service.of({\n        resumeSuspendedSessions: Effect.gen(function* () {', `if (Ultra.checking()) {
        const [binding] = yield* db.all<{ value: string }>(sql\x60
          SELECT value FROM kv WHERE key = \${Ultra.pairingKey}
        \x60).pipe(Effect.orDie)
         const children = yield* db.all<{ id: string; parent_id: string; marker?: string }>(sql\x60
           SELECT s.id, s.parent_id, json_extract(s.metadata, '$.kodaWorkerV1') AS marker
           FROM session_v2 s WHERE s.parent_id IS NOT NULL AND (
            json_extract(s.metadata, '$.kodaReadOnlyV1') = 1 OR
            (s.version GLOB '2.6.7-koda.[1-6]' AND s.agent IN ('general', 'explore') AND (
              EXISTS (SELECT 1 FROM session_message m WHERE m.session_id = s.id AND m.type = 'user'
                AND instr(json_extract(m.data, '$.text'), \${Ultra.assignmentPrefix}) = 1) OR
              (json_extract(s.model, '$.variant') = 'xhigh' AND NOT EXISTS
                (SELECT 1 FROM session_message m WHERE m.session_id = s.id AND m.type = 'user'))
            ))
          )
        \x60).pipe(Effect.orDie)
         const identity = Ultra.verifyStorage(binding?.value, children.map(row => ({ ...row, marker: row.marker ?? undefined })))
        if (identity && !binding) {
          const now = Date.now()
          yield* db.run(sql\x60INSERT INTO kv (key, value, time_created, time_updated)
            VALUES (\${Ultra.pairingKey}, \${identity}, \${now}, \${now})\x60).pipe(Effect.orDie)
        }
      }
      if (Ultra.unavailableStorage()) {
        const rows = yield* db.all<{ id: string }>(sql\x60
          SELECT id FROM session_v2 WHERE parent_id IS NOT NULL OR time_suspended IS NOT NULL OR doorbell = 1
          UNION SELECT session_id FROM session_inbox
          UNION SELECT session_id FROM job
          UNION SELECT child_session_id FROM job WHERE child_session_id IS NOT NULL
        \x60).pipe(Effect.orDie)
        Ultra.isolate(new Set(rows.map(row => row.id)))
      }
      return Service.of({
        resumeSuspendedSessions: Effect.gen(function* () {
          if (Ultra.unavailableStorage()) return`],
  ['const allPending = yield* jobs.pendingBackground', `let outstanding = yield* jobs.pendingBackground
          // An interrupted write can leave Core's claim without a matching
          // job row. Retire that claim before the direct-resume sweep.
          if (Ultra.desktopService()) {
            const claims = new Set([...(yield* store.listSuspended()), ...(yield* SessionDoorbell.listRinging(db, { includeMuted: true }))])
            for (const row of outstanding) if (row.recovery.kind === "subagent") claims.add(row.recovery.childSessionID)
            for (const id of claims) {
              if (active.has(id)) continue
              const session = yield* store.get(id)
              if (session && (Ultra.orphan(session) || Ultra.inherited(id))) yield* SessionDoorbell.abandon(db, id)
            }
            // Rebuild only a cancellation notice. Write it to Core's durable
            // outbox before retiring the running ledger entry, never enqueue
            // another child request. Core verifies the parent on delivery.
            const missing = Ultra.missingReports(outstanding, active)
            for (const { child, root } of missing) {
              const session = yield* store.get(child)
              if (!session || session.parentID !== root || Ultra.orphan(session) || !(yield* store.get(root))) {
                Ultra.incomplete()
                continue
              }
              yield* jobs.recordSubagentReport({
                notificationID: SessionMessage.ID.create(), status: "cancelled", output: Ultra.interruption,
                recovery: { kind: "subagent", childSessionID: child, parentSessionID: root,
                  agent: session.agent ?? "general", description: "Interrupted read-only task" },
              })
            }
            if (missing.length) outstanding = yield* jobs.pendingBackground
          }
          const allPending = Ultra.recover(outstanding, active)
          if (Ultra.unavailableStorage()) return
          for (const [id, muted] of Ultra.mutedNotices()) {
            yield* inbox.serialized(id, inbox.discardMuted(id, muted))
          }`],
  ['yield* SubagentCompletion.deliver(\n            notices,', `const deliver = SubagentCompletion.deliver(
            notices,`],
  ['            { join },\n          )\n        }).pipe(', `            { join },
          )
          if (!Ultra.child(recovery.childSessionID)) return yield* deliver
          yield* inbox.serialized(recovery.parentSessionID, Effect.suspend(() =>
            Ultra.silent(recovery.childSessionID) ? jobs.completeBackground(notificationID) : deliver))
        }).pipe(`],
  ['const join =\n            (recovery.outstanding?.length ?? 0)', `if (Ultra.silent(recovery.childSessionID)) return yield* jobs.completeBackground(notificationID)
          const join =
            (recovery.outstanding?.length ?? 0)`],
  // Core keeps conflicting or undeliverable notices for the next boot. Do
  // not offer new assignments while a managed notice is still outstanding.
  ['// A directly driven child can also settle', `if (Ultra.recovering() && (yield* jobs.pendingBackground).some(row =>
              row.recovery.kind === "subagent" && Ultra.inherited(row.recovery.childSessionID))) Ultra.incomplete()
            // A directly driven child can also settle`],
])
const here = fileURLToPath(new URL('.', import.meta.url))
for (const [file, text] of files) writeFileSync(file, text.replace(/^import \* as Ultra from .*\n/, line => text.includes('Ultra.') ? line : ''))
const ultraSource = readFileSync(join(here, 'koda-ultra.ts'), 'utf8')
if (!ultraSource.includes('const archived = true') || !ultraSource.includes('const enabled = !archived &&')) {
  throw Error('Ultra is archived: refusing to build an overlay without the archive gate')
}
copyFileSync(join(here, 'koda-ultra.ts'), join(src, 'koda-ultra.ts'))
copyFileSync(join(here, '../../apps/desktop/src/workspace/servers/sidecar/reasoning.js'), join(src, 'koda-reasoning.js'))
