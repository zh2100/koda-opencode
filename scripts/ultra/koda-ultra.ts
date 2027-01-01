// Installed in packages/core/src by build.ps1. The CLI owns these records;
// no preference or transcript entry is interpreted as a grant.
import { createHash, createHmac, randomBytes, timingSafeEqual } from "node:crypto"
import { existsSync, mkdirSync, readFileSync, renameSync, unlinkSync, writeFileSync } from "node:fs"
import { Context } from "effect"
import { join } from "node:path"
import { Model } from "@opencode/schema/model"
import type { Session } from "@opencode/schema/session"
import type { SessionMessage } from "@opencode/schema/session-message"
import type { Agent } from "@opencode/schema/agent"
import type { Tool } from "@opencode/schema/tool"
import type { ToolEditor } from "@opencode/plugin/effect/tool"
import type { Job } from "./job.js"
import { ultraCandidate } from "./koda-reasoning.js"

const mode = "koda-ultra"
const version = "koda.ultra.v1"
const service = process.env.KODA_SERVICE_ROOT
const dir = service && join(service, "ultra-v1")
const hash = (data: string | Buffer) => createHash("sha256").update(data).digest("hex")
const boot = randomBytes(32).toString("hex")
const place = (s: Session.Info) => s.location.directory.replaceAll("\\", "/").replace(/\/+$/, "")
const domain = (s: Session.Info) => hash(JSON.stringify([s.projectID, place(s), s.location.workspaceID]))
const desktop = !!dir && process.env.OPENCODE_CLIENT === "desktop" && process.argv.includes("--service")
export const desktopService = () => desktop
// Archived after repeated upstream request blocking. The ledger and recovery
// code remain available for inspection and future migration, while this build
// never offers or admits a managed Ultra request.
const archived = true
const enabled = !archived && desktop && process.env.KODA_ULTRA_MANAGED === version
// Bind execution to the snapshot that offered the direct tool. Re-reading the
// current selection alone could turn a revoked call into an ordinary one.
export const Invocation = Context.Reference<string | undefined>("koda/UltraInvocation", { defaultValue: () => undefined })
// Only the creating fiber may submit the assignment. HTTP clients cannot
// supply this context, including while the new child is still being prepared.
export const Assignment = Context.Reference<string | undefined>("koda/UltraAssignment", { defaultValue: () => undefined })

type Choice = { root: string; location: string; model: Model.Ref; token: string }
type Work = { root: string; turn: string; call: string; child: string; steps: number; agent: string; model: Model.Ref; location: string; token: string }
type State =
  | { phase: "reserved"; work: Work }
  | { phase: "running"; work: Work }
  | { phase: "stopping"; work: Work }
  | { phase: "completed" | "error" | "cancelled" | "stopped" | "released"; work: Work }
type Event = "start" | "request" | "stop" | "completed" | "error" | "cancelled" | "release"
function step(state: State, event: Event): State {
  if (!active(state)) return state
  if (event === "release") return { phase: "released", work: state.work }
  if (state.phase === "reserved" && (event === "stop" || event === "cancelled")) return { phase: "released", work: state.work }
  if (event === "stop") return { phase: "stopping", work: state.work }
  if (event === "start") return state.phase === "reserved" ? { ...state, phase: "running" } : state
  if (event === "request") {
    if (state.phase !== "running" || state.work.steps >= 12) throw new Error("Read-only task stopped or exhausted")
    return { ...state, work: { ...state.work, steps: state.work.steps + 1 } }
  }
  return { phase: state.phase === "stopping" ? "stopped" : event, work: state.work }
}
const active = (s: State) => ["reserved", "running", "stopping"].includes(s.phase)
type Turn = { id: string; policy: "ordinary" | "review" | "blocked" | "stopped" | Choice; generation: string }
type Rewrite = { original: string; replacement: string }
type RecordSet = {
  revision?: number
  pairing?: string
  jobs: Record<string, State>
  pending: Record<string, Choice>
  delivered: Record<string, string>
  turns: Record<string, Turn>
  rewrites: Record<string, Rewrite>
  notices: Record<string, SessionMessage.ID>
  stoppedTurns: Record<string, true>
}
export const pairingKey = "koda.ultra.v1.pairing"
export const assignmentPrefix = "Read-only assignment. Report evidence and gaps within 12 steps."
type ChildRecord = { id: string; parent_id: string; marker?: string }
const workerMarkerFor = (key: Buffer, work: Work) => createHmac("sha256", key)
  .update(JSON.stringify([work.child, work.root, work.turn, work.call, work.agent, work.location]))
  .digest("hex")
function open(binding: string | undefined, children: readonly ChildRecord[]) {
  // A preview restarted without the opt-in still owns its read-only work.
  if (!dir || !desktop) return
  const first = !existsSync(dir)
  if (first && (binding !== undefined || children.length)) throw new Error("Missing Koda ledger directory")
  if (first && !enabled) return
  if (first) mkdirSync(dir, { mode: 0o700 })
  const file = join(dir, "ledger.json")
  const keyFile = join(dir, "key")
  const intentFile = join(dir, "ledger.intent")
  if (existsSync(file + ".new")) throw new Error("Interrupted Koda ledger transaction")
  let intent: { version: string; revision: number } | undefined
  if (existsSync(intentFile)) {
    let parsed: unknown
    try {
      parsed = JSON.parse(readFileSync(intentFile, "utf8"))
    } catch {
      throw new Error("Invalid Koda ledger transaction intent")
    }
    if (parsed === null || typeof parsed !== "object" ||
        typeof (parsed as { version?: unknown }).version !== "string" ||
        !Number.isSafeInteger((parsed as { revision?: unknown }).revision) ||
        ((parsed as { revision: number }).revision) < 1)
      throw new Error("Invalid Koda ledger transaction intent")
    intent = parsed as { version: string; revision: number }
  }
  let data: RecordSet
  if (!first) {
    data = JSON.parse(readFileSync(file, "utf8"))
    const dictionary = (v: unknown) => v !== null && typeof v === "object" && !Array.isArray(v)
    if (![data.turns, data.jobs, data.pending, data.delivered].every(dictionary)) throw new Error("Incomplete Koda ledger")
    data.rewrites ??= {}
    data.notices ??= {}
    data.stoppedTurns ??= {}
    if (![data.rewrites, data.notices, data.stoppedTurns].every(dictionary)) throw new Error("Invalid Koda ledger")
    for (const turn of Object.values(data.turns)) {
      if (!turn?.id || !(dictionary(turn.policy) || ["ordinary", "blocked", "stopped", "review"].includes(String(turn.policy))))
        throw new Error("Invalid Koda turn")
    }
    for (const move of Object.values(data.rewrites)) {
      if (typeof move?.original !== "string" || typeof move.replacement !== "string" || move.original === move.replacement)
        throw new Error("Invalid Koda rewrite")
    }
    if (Object.values(data.stoppedTurns).some(value => value !== true) ||
        Object.values(data.notices).some(id => typeof id !== "string" || !id.startsWith("msg_")))
      throw new Error("Invalid Koda notification")
    for (const [id, job] of Object.entries(data.jobs)) {
      if (job.work?.child !== id || !job.work.root || !job.work.turn || !Number.isInteger(job.work.steps) ||
          job.work.steps < 0 || job.work.steps > 12 || (!active(job) && !["completed", "error", "cancelled", "stopped", "released"].includes(job.phase)))
        throw new Error("Invalid Koda job record")
    }
  } else {
    data = { revision: 0, jobs: {}, pending: {}, delivered: {}, turns: {}, rewrites: {}, notices: {}, stoppedTurns: {} }
    writeFileSync(keyFile, randomBytes(32), { flag: "wx", mode: 0o600, flush: true })
  }
  const key = readFileSync(keyFile)
  if (key.length !== 32) throw new Error("Invalid Koda admission key")
  if (data.revision !== undefined && (!Number.isSafeInteger(data.revision) || data.revision < 0))
    throw new Error("Invalid Koda ledger revision")
  const transaction = intent
  if (transaction) {
    if (data.revision !== transaction.revision) throw new Error("Incomplete Koda ledger transaction")
    // The ledger rename completed before the process stopped. The intent is
    // only a recovery receipt in this case, so clearing it is safe and does
    // not re-run any paid request or mutate the ledger contents.
    unlinkSync(intentFile)
  }
  // Never adopt a different key or start with empty accounting over a Core
  // database that already contains workers. This check precedes any rewrite.
  if (children.some(row => {
    const job = data.jobs[row.id]
    return !job || job.work.root !== row.parent_id ||
      (row.marker !== undefined && workerMarkerFor(key, job.work) !== row.marker)
  })) throw new Error("Missing or mismatched Koda worker")
  if (data.pairing === undefined && binding === undefined) data.pairing = randomBytes(32).toString("hex")
  if (typeof data.pairing !== "string" || !/^[a-f0-9]{64}$/.test(data.pairing)) throw new Error("Invalid Koda pairing")
  const identity = JSON.stringify(createHmac("sha256", key).update(pairingKey).update(data.pairing).digest("hex"))
  if (binding !== undefined && binding !== identity) throw new Error("Mismatched Koda storage")
  const save = () => {
    const revision = (data.revision ?? 0) + 1
    writeFileSync(intentFile, JSON.stringify({ version, boot, revision, at: Date.now() }), { flag: "wx", mode: 0o600, flush: true })
    data.revision = revision
    writeFileSync(file + ".new", JSON.stringify(data), { flag: "wx", mode: 0o600, flush: true })
    renameSync(file + ".new", file)
    unlinkSync(intentFile)
  }
  // Never reissue authority after a process boundary. Unknown running jobs
  // continue occupying a slot until Job settles them. Refuse lost reservations.
  for (const turn of Object.values(data.turns)) if (typeof turn.policy === "object") turn.policy = "blocked"
  for (const [id, job] of Object.entries(data.jobs)) {
    if (job.phase === "reserved") data.jobs[id] = step(job, "cancelled")
  }
  data.pending = {}
  save()
  const inherited = new Set(Object.keys(data.jobs))
  return { data, key, save, inherited, identity }
}
type Storage =
  | { phase: "cold" | "checking" | "off" }
  | { phase: "recovering" | "ready" | "incomplete"; ledger: NonNullable<ReturnType<typeof open>> }
  | { phase: "unavailable" }
  | { phase: "restricted"; held: ReadonlySet<string> }
type StorageEvent = { type: "opened"; ledger: ReturnType<typeof open> } | { type: "check" | "failed" | "recovered" | "incomplete" } | { type: "isolate"; held: ReadonlySet<string> }
function transition(state: Storage, event: StorageEvent): Storage {
  switch (event.type) {
    case "check": return state.phase === "cold" ? { phase: "checking" } : state
    case "opened": return state.phase !== "checking" ? state : event.ledger ? { phase: "recovering", ledger: event.ledger } : { phase: "off" }
    case "failed": return state.phase === "checking" ? { phase: "unavailable" } : state
    case "incomplete": return state.phase === "recovering" ? { ...state, phase: "incomplete" } : state
    case "recovered": return state.phase === "recovering" ? { ...state, phase: "ready" } : state
    case "isolate": return state.phase === "off" || state.phase === "restricted" ? state : { phase: "restricted", held: event.held }
  }
}
let storage: Storage = { phase: "cold" }
const current = () => "ledger" in storage ? storage.ledger : undefined
export const checking = () => storage.phase === "checking"
export const incomplete = () => { storage = transition(storage, { type: "incomplete" }) }
export const recovering = () => storage.phase === "recovering"
export const recovered = () => { storage = transition(storage, { type: "recovered" }) }
export const offers = () => enabled && storage.phase === "ready"
// If a commit fails, retire the whole authority in this process. Remember
// affected IDs without retaining a live ledger or retrying a partial write.
function save() {
  const ledger = current()
  if (!ledger) return false
  try {
    ledger.save()
    return true
  } catch {
    const { turns, pending, jobs } = ledger.data
    const held = new Set(Object.keys(jobs))
    for (const job of Object.values(jobs)) if (active(job)) held.add(job.work.root)
    for (const [root, turn] of Object.entries(turns)) if (turn.policy !== "ordinary") held.add(root)
    for (const choice of Object.values(pending)) held.add(choice.root)
    isolate(held)
    console.warn("Koda Ultra write failed. Delegation suspended; preserve the service data for recovery.")
    return false
  }
}
export const unavailableStorage = () => storage.phase === "unavailable" || storage.phase === "restricted"
export const isolate = (held: ReadonlySet<string>) => { storage = transition(storage, { type: "isolate", held }) }
export const held = (id: string) => storage.phase === "unavailable" || (storage.phase === "restricted" && storage.held.has(id))
// Run only in the process owning the listener. A CLI invocation, foreground
// server or losing service contender must never reset the active ledger.
export function activate() {
  if (desktop && !archived) storage = transition(storage, { type: "check" })
}
export function verifyStorage(binding: string | undefined, children: readonly ChildRecord[]) {
  if (!checking()) return
  try {
    const ledger = open(binding, children)
    storage = transition(storage, { type: "opened", ledger })
    return ledger?.identity
  } catch {
    storage = transition(storage, { type: "failed" })
    console.warn("Koda Ultra storage unavailable. Delegation and automatic session recovery are disabled. Preserve the ledger and key for recovery.")
  }
}
// The marker is written with Session.Created in Core, independently of the
// ledger. It can only restrict access. A restored or missing ledger must never
// turn an orphaned automatic child into an unrestricted manual session.
const orphaned = new Set<string>()
export function orphan(s: Session.Info) {
  if (desktop && s.parentID && s.metadata?.kodaReadOnlyV1 === true && owner(s.id) !== s.parentID)
    orphaned.add(s.id)
  return orphaned.has(s.id)
}
export function closed(s: Session.Info, assignment?: string) {
  if (held(s.id) || orphan(s)) return true
  const data = current()?.data
  const job = data?.jobs[s.id]
  return !!job && (job.phase !== "reserved" || assignment !== s.id)
}
// Only reconcile work inherited at process start. A new job may begin while
// Core's asynchronous restart sweep is fetching the durable outbox.
export const inherited = (id: string) => current()?.inherited.has(id) || orphaned.has(id)
export function missingReports(pending: readonly Job.Background[], live: ReadonlySet<Session.ID>) {
  const ledger = current()
  if (!ledger) return []
  const present = new Set(pending.flatMap(row => row.recovery.kind === "subagent" ? [row.recovery.childSessionID] : []))
  return [...ledger.inherited].flatMap(id => {
    const job = ledger.data.jobs[id]
    const child = id as Session.ID
    if (job?.phase !== "running" || live.has(child) || present.has(child) || silent(id) || ledger.data.notices[id]) return []
    return [{ child, root: job.work.root as Session.ID }]
  })
}
export const interruption = "Read-only task interrupted by restart. Check any partial results directly."
export function recover(pending: readonly Job.Background[], live: ReadonlySet<Session.ID>): readonly Job.Background[] {
  const data = current()?.data
  if (!data && !orphaned.size) return pending
  // Never replay an interrupted paid request. Feed orphaned automatic jobs
  // through Core's durable cancellation path (claim, doorbell, report).
  const recovered = pending.map(row => {
    if (row.recovery.kind !== "subagent" || !inherited(row.recovery.childSessionID) || row.status !== "running" || live.has(row.recovery.childSessionID)) return row
    return { ...row, status: "cancelled" as const, error: undefined, output: interruption }
  })
  if (!data) return recovered
  const rows = new Map(recovered.filter(row => row.recovery.kind === "subagent").map(row => [row.id, row]))
  for (const [id, job] of Object.entries(data.jobs)) {
    if (!inherited(id) || !active(job) || live.has(id as Session.ID)) continue
    const row = rows.get(id)
    if (row?.status === "running" && row.recovery.kind === "subagent" && row.recovery.parentSessionID === job.work.root && row.recovery.childSessionID === id) continue
    // With no durable job to resume, fail closed. Keep the child classified as
    // read-only and its start charged, even after an interrupted creation.
    data.jobs[id] = step(job, row?.status === "completed" || row?.status === "error" ? row.status : "cancelled")
  }
  save()
  return recovered
}
const same = (a?: Model.Ref, b?: Model.Ref) => a && b && a.id === b.id && a.providerID === b.providerID
const pendingKey = (root: string, id: string) => hash(JSON.stringify([root, id]))
// Queue rewrites admit the replacement first (packages/app/src/session/composer/queue.ts).
// A failed rewrite withdraws the copy. Only cancellation of the original may
// transfer its live binding. A restart drops authority but retains the ID pair
// so a partially committed rewrite cannot execute both prompts on recovery.
type Move = Rewrite & { from: string; to: string; choice: Choice; delivery: string }
// Undo requires a new desktop proof. A withdrawn ID is never itself usable
// again. Keep only short-lived, in-memory evidence for the Undo toast.
const removed = new Map<string, { choice: Choice; expires: number }>()
// Prompt materialization can await plugins or attachments. A stop or explicit
// change made during that wait also invalidates the still-unbound selection.
const revocations = new Map<string, symbol>()
export const revision = (root: string) => revocations.get(root)
function pruneRemoved() {
  const now = Date.now()
  for (const [key, row] of removed) if (row.expires <= now) removed.delete(key)
}
function forgetMove(root: string, key: string) {
  const data = current()?.data
  const move = data?.rewrites[key]
  if (!data || !move) return
  delete data.rewrites[pendingKey(root, move.original)]
  delete data.rewrites[pendingKey(root, move.replacement)]
  return move
}
export function paired(root: string, id: string) {
  const move = current()?.data.rewrites[pendingKey(root, id)]
  return move && (move.original === id ? move.replacement : move.original)
}
export function retired(root: string, id: string) {
  return current()?.data.delivered[pendingKey(root, id)] === "withdrawn"
}
// Called inside the inbox lock, after checking the database for a duplicate.
export function conflicts(root: string, id: string, proof: unknown, move?: Move) {
  const data = current()?.data
  if (!data) return false
  const key = pendingKey(root, id)
  if (data.delivered[key] || data.rewrites[key] || data.pending[key]) return true
  if (!Array.isArray(proof) || typeof proof[0] !== "string") return false
  const from = pendingKey(root, proof[0])
  if (data.rewrites[from]) return true
  if (!move) return !!data.delivered[from] && data.delivered[from] !== "withdrawn"
  pruneRemoved()
  return (data.pending[from] ?? removed.get(from)?.choice) !== move.choice
}
export function prepareMove(s: Session.Info, id: string, delivery: string, metadata: Record<string, unknown>, proof: unknown) {
  const ledger = current()
  if (!offers() || !ledger || !interactive(s) || !Array.isArray(proof) || proof.length !== 2) return
  const [old, receipt] = proof
  if (typeof old !== "string" || old === id || typeof receipt !== "string") return
  const match = /^(\d+):([a-f0-9]{64})$/.exec(receipt)
  if (!match || Math.abs(Date.now() / 1000 - Number(match[1])) > 90) return
  const raw = JSON.stringify(["move", s.id, old, id, delivery, Number(match[1])])
  if (!timingSafeEqual(createHmac("sha256", ledger.key).update(raw).digest(), Buffer.from(match[2], "hex"))) return
  const from = pendingKey(s.id, old), to = pendingKey(s.id, id)
  pruneRemoved()
  const choice = ledger.data.pending[from] ?? removed.get(from)?.choice
  if (!choice || choice.root !== s.id || choice.location !== domain(s)) return
  metadata.kodaQueuedEffort = choice.model.variant === mode ? "Ultra" : choice.model.variant || "default"
  return { from, to, choice, delivery, original: old, replacement: id }
}
// Write the pair before the second row can become durable. After a crash the
// first delivery wins even if the process never reached the client DELETE.
export function beginMove(move: Move) {
  const data = current()?.data
  if (!data) return false
  if (!data.pending[move.from]) return true
  data.rewrites[move.from] = data.rewrites[move.to] = { original: move.original, replacement: move.replacement }
  return save()
}
export function abandonMove(move: Move) {
  if (forgetMove(move.choice.root, move.to)) save()
}
export function stageMove(move: Move) {
  const data = current()?.data
  if (!data) return
  if (removed.get(move.from)?.choice === move.choice) {
    removed.delete(move.from)
    data.pending[move.to] = move.choice
  } else if (move.delivery === "steer") cancel(move.choice.root, move.original)
  if (move.delivery === "steer" && move.choice.model.variant !== mode) revoke(move.choice.root, true)
  save()
}
export function efforts(message: SessionMessage.ModelSelected): SessionMessage.ModelSelected {
  const effective = (ref: Model.Ref) => ref.variant === mode ? Model.Ref.make({ ...ref, variant: Model.VariantID.make("xhigh") }) : ref
  return { ...message, model: effective(message.model), previous: message.previous && effective(message.previous) }
}

// The candidate is created after provider and config merges. Never inherit an
// experimental capability from a provider, config file or another plugin.
export function catalog(info: Model.Info): Model.Info {
  const ledger = current()
  const experimental = { ...info.experimental }
  delete experimental.kodaUltra
  const base = info.experimental?.kodaUltra ? { ...info, experimental } : info
  if (!offers() || !ledger) return base
  const variant = ultraCandidate(base)
  if (!variant) return base
  // Different location instances may merge the same settings in different key orders.
  const canonical = JSON.stringify(base, (_, v) => v && typeof v === "object" && !Array.isArray(v)
    ? Object.fromEntries(Object.keys(v).sort().map(k => [k, v[k]])) : v)
  const token = createHmac("sha256", ledger.key).update(boot).update(canonical).digest("hex")
  return { ...base, variants: [...base.variants, variant], experimental: { ...experimental, kodaUltra: version + ":" + token } }
}

const interactive = (s: Session.Info) => !s.parentID && !s.fork && !s.revert && !s.location.workspaceID && s.metadata?.automation == null && s.metadata?.side == null && (!s.agent || s.agent === "build")
export function accept(s: Session.Info, id: string, metadata: Record<string, unknown> | undefined, models: readonly Model.Info[]) {
  const ledger = current()
  if (!metadata) return
  const receipt = metadata.kodaAdmission
  delete metadata.kodaAdmission
  delete metadata.kodaQueuedEffort
  if (!offers() || !ledger || !interactive(s) || typeof receipt !== "string") return
  const m = metadata.model as { providerID?: string; modelID?: string; variant?: string } | undefined
  const info = models.find(v => v.providerID === m?.providerID && v.id === m.modelID)
  const token = info?.experimental?.kodaUltra?.split(":")[1]
  const match = /^(\d+):([a-f0-9]{64})$/.exec(receipt)
  if (!match || !info || !token || Math.abs(Date.now() / 1000 - Number(match[1])) > 90) return
  const variant = m?.variant ?? ""
  if (variant && !info.variants.some(v => v.id === variant)) return
  const raw = JSON.stringify([token, s.id, id, place(s), info.providerID, info.id, variant, Number(match[1])])
  if (!timingSafeEqual(createHmac("sha256", ledger.key).update(raw).digest(), Buffer.from(match[2], "hex"))) return
  const model = Model.Ref.make({ providerID: info.providerID, id: info.id, ...(variant ? { variant: Model.VariantID.make(variant) } : {}) })
  metadata.kodaQueuedEffort = variant === mode ? "Ultra" : variant || "default"
  return { root: s.id, location: domain(s), model, token }
}

export function bind(s: Session.Info, id: string, queue: boolean, choice?: Choice) {
  const data = current()?.data
  if (!data || s.parentID) return
  const root = s.id
  const key = pendingKey(root, id)
  if (data.delivered[key] || data.pending[key]) return
  if (!queue && choice?.model.variant !== mode) revoke(root, !!choice)
  if (choice) data.pending[key] = choice
  save()
}
export function cancel(root: string, id: string) {
  const data = current()?.data
  const key = pendingKey(root, id)
  const move = forgetMove(root, key)
  if (!data) return
  if (!data.pending[key]) {
    if (move) {
      data.delivered[key] = "withdrawn"
      save()
    }
    return
  }
  if (move?.original === id) data.pending[pendingKey(root, move.replacement)] = data.pending[key]
  else {
    pruneRemoved()
    removed.set(key, { choice: data.pending[key], expires: Date.now() + 90_000 })
  }
  data.delivered[key] = "withdrawn"
  delete data.pending[key]
  save()
}
export function steer(root: string, id: string) {
  const choice = current()?.data.pending[pendingKey(root, id)]
  if (choice?.model.variant !== mode) revoke(root, !!choice)
}
export function revoke(root: string, queued = false) {
  const data = current()?.data
  if (!data) return
  if (queued) revocations.set(root, Symbol())
  const turn = data.turns[root]
  if (turn && typeof turn.policy === "object") turn.policy = "review"
  if (queued) for (const [key, row] of removed) if (row.choice.root === root) removed.delete(key)
  if (queued) for (const [key, choice] of Object.entries(data.pending)) {
    if (choice.model.variant === mode && choice.root === root) {
      data.delivered[key] = "withdrawn"
      delete data.pending[key]
    }
  }
  save()
}
export function deliver(s: Session.Info, items: readonly { id: string; type: string; delivery: string }[], fresh: boolean, models: readonly Model.Info[]) {
  const data = current()?.data
  if (!data || s.parentID) return
  let model = s.model
  for (const item of items) {
    if (item.type !== "user") continue
    const key = pendingKey(s.id, item.id)
    if (data.delivered[key] && data.delivered[key] !== "withdrawn") continue
    forgetMove(s.id, key)
    const choice = data.pending[key]
    delete data.pending[key]
    const prior = data.turns[s.id]
    const id = fresh || !prior || prior.policy === "stopped" ? item.id : prior.id
    fresh = false
    data.delivered[key] = id
    const live = models.find(m => m.id === model?.id && m.providerID === model.providerID)
    const valid = choice && interactive(s) && choice.location === domain(s) && same(model, choice.model) && live?.experimental?.kodaUltra === version + ":" + choice.token
    if (valid && (choice.model.variant === mode || model?.variant === mode)) model = choice.model
    const authorized = valid && model?.variant === mode && choice.model.variant === mode
    if (!authorized && model?.variant === mode && live?.experimental?.kodaUltra) {
      model = Model.Ref.make({ ...model, variant: Model.VariantID.make("xhigh") })
    }
    data.turns[s.id] = { id, generation: item.id, policy: prior?.id === id && prior.policy === "blocked" ? "blocked" : authorized ? choice : "ordinary" }
  }
  save()
  return model?.variant !== s.model?.variant ? model : undefined
}

export function finish(root: string) {
  const turn = current()?.data.turns[root]
  if (!turn || typeof turn.policy !== "object") return
  turn.policy = "review"
  save()
}
export function failure(id: string) {
  const data = current()?.data
  const job = data?.jobs[id]
  if (job && job.work.turn === data?.turns[job.work.root]?.id) deny(job.work.root)
  else if (typeof data?.turns[id]?.policy === "object") deny(id)
}

export function deny(root: string) {
  const data = current()?.data
  if (!data?.turns[root] || data.turns[root].policy === "stopped") return
  data.turns[root].policy = "blocked"
  save()
}
// If a permission, depth limit or context hook removed the tool before the
// first assignment, stay solo for this turn and report that decision once.
export function unavailable(root: string, generation?: string) {
  const data = current()?.data
  if (!activeGeneration(root, generation) || jobs(root).some(j => j.work.turn === data?.turns[root]?.id)) return false
  deny(root)
  return true
}
export function stop(root: string) {
  const data = current()?.data
  if (!data) return []
  revoke(root, true)
  const turn = data.turns[root]
  if (turn && (turn.policy !== "ordinary" || jobs(root).some(j => j.work.turn === turn.id))) {
    data.stoppedTurns[pendingKey(root, turn.id)] = true
    turn.policy = "stopped"
  }
  const ids = []
  for (const job of Object.values(data.jobs)) {
    if (job.work.root !== root || !active(job) || (turn && turn.id !== job.work.turn)) continue
    data.jobs[job.work.child] = step(job, job.phase === "reserved" ? "cancelled" : "stop")
    ids.push(job.work.child)
  }
  save()
  return ids
}
export function settle(child: string, status: "completed" | "error" | "cancelled") {
  const data = current()?.data
  const job = data?.jobs[child]
  if (!data || !job || !active(job)) return
  data.jobs[child] = step(job, status)
  if (status === "error" && job.work.turn === data.turns[job.work.root]?.id) deny(job.work.root)
  save()
}

export const managed = () => !!current()
export const stopped = (root: string) => current()?.data.turns[root]?.policy === "stopped"
export function silent(id: string) {
  const data = current()?.data
  if (held(id) || orphaned.has(id)) return true
  const job = data?.jobs[id]
  if (!job) return false
  return job.phase === "stopping" || job.phase === "stopped" || job.phase === "released" || !!data?.stoppedTurns[pendingKey(job.work.root, job.work.turn)]
}
// A notice may already have rung the inbox before Stop acquired the lock.
// Remove only IDs assigned by this service to this root's stopped workers.
export function mutedNotices(root?: string) {
  const data = current()?.data
  const notices = new Map<Session.ID, SessionMessage.ID[]>()
  if (!data) return notices
  for (const [id, notice] of Object.entries(data.notices)) {
    const parent = owner(id)
    if (!parent || (root && parent !== root) || !silent(id)) continue
    const list = notices.get(parent) ?? []
    list.push(notice)
    notices.set(parent, list)
  }
  return notices
}
// A read-only child has one lifetime. Reuse the first notification ID for
// inbox reconciliation even if Core re-creates an outbox row on recovery.
export function notice(child: string, id?: SessionMessage.ID) {
  const data = current()?.data
  if (!data?.jobs[child] || !id) return id
  if (data.notices[child]) return data.notices[child]
  data.notices[child] = id
  save()
  return id
}
export const owner = (id: string) => current()?.data.jobs[id]?.work.root as Session.ID | undefined
export const child = (id: string) => !!current()?.data.jobs[id] || orphaned.has(id) || held(id)
export const workerMarker = (id: string) => {
  const ledger = current()
  const work = ledger?.data.jobs[id]?.work
  return work ? workerMarkerFor(ledger.key, work) : undefined
}
export const generation = (root: string) => current()?.data.turns[root]?.generation
export const activeGeneration = (root: string, id?: string) => id !== undefined && generation(root) === id && typeof current()?.data.turns[root]?.policy === "object"
export function authorized(s: Session.Info, id: string | undefined, ref: Model.Ref, token?: string) {
  const policy = current()?.data.turns[s.id]?.policy
  return typeof policy === "object" && activeGeneration(s.id, id) && same(ref, policy.model) && token === version + ":" + policy.token
}
export const controlledID = (id: string) => child(id) || (current()?.data.turns[id]?.policy ?? "ordinary") !== "ordinary"
export const controlled = (s: Session.Info) => controlledID(s.id)
const jobs = (root: string) => Object.values(current()?.data.jobs ?? {}).filter(j => j.work.root === root && j.phase !== "released")
const overrides = (agent: Agent.Info) => Object.values(agent.request).some(value => value && Object.keys(value).length > 0)
export const worker = (agent: Agent.Info) => ["general", "explore"].includes(agent.id) && agent.mode === "subagent" && !agent.hidden && !agent.model && !overrides(agent)
export function eligible(s: Session.Info, agent: Agent.Info, info?: Model.Info, checking?: string) {
  const turn = current()?.data.turns[s.id]
  const policy = turn?.policy
  if (!offers() || !turn || !policy || typeof policy !== "object" || !interactive(s) || agent.id !== "build" || agent.hidden || agent.system !== undefined || agent.instructions !== undefined || agent.mode !== "primary" || overrides(agent)) return false
  if (!same(s.model, policy.model) || s.model?.variant !== mode || domain(s) !== policy.location || info?.experimental?.kodaUltra !== version + ":" + policy.token) return false
  const all = jobs(s.id).filter(j => j.work.child !== checking)
  return all.filter(active).length < 2 && all.filter(j => j.work.turn === turn.id).length < 2
}
export function request(id: string, session: Session.Info, model: Model.Ref, token: string | undefined, agent: Agent.Info) {
  const data = current()?.data
  if (held(id) || orphan(session)) return "exhausted"
  const job = data?.jobs[id]
  if (!data || !job) return false
  if (!enabled || token !== version + ":" + job.work.token || job.phase !== "running" || job.work.steps >= Math.min(12, agent.steps ?? 12) ||
      session.parentID !== job.work.root || domain(session) !== job.work.location || agent.id !== job.work.agent ||
      !worker(agent) || model.variant !== "xhigh" || !same(job.work.model, model)) return "exhausted"
  data.jobs[id] = step(job, "request")
  if (!save()) return "exhausted"
  return job.work.steps + 1 === Math.min(12, agent.steps ?? 12)
}
export function reserve(root: string, generation: string, call: string, child: string, agent: string) {
  const data = current()?.data
  const turn = data?.turns[root]
  if (!turn || !data || turn.generation !== generation || typeof turn.policy !== "object") return
  const all = jobs(root)
  const previous = priorCall(root, call)
  if (previous) return previous
  if (all.filter(active).length >= 2 || all.filter(j => j.work.turn === turn.id).length >= 2) return
  const job: State = { phase: "reserved", work: { root, child, turn: turn.id, call, steps: 0, agent, model: turn.policy.model, location: turn.policy.location, token: turn.policy.token } }
  data.jobs[child] = job
  return save() ? job : undefined
}
export function priorCall(root: string, call: string) {
  const data = current()?.data
  return Object.values(data?.jobs ?? {}).find(j => j.work.root === root && j.work.turn === data?.turns[root]?.id && j.work.call === call)
}
export function release(id: string, failedStart = false) {
  const data = current()?.data
  const job = data?.jobs[id]
  if (!data || !job || (job.phase !== "reserved" && !(failedStart && job.phase === "running" && job.work.steps === 0))) return
  data.jobs[id] = step(job, "release")
  save()
}
export function start(id: string, generation: string) {
  const data = current()?.data
  const job = data?.jobs[id]
  if (!data || job?.phase !== "reserved") return false
  const turn = data.turns[job.work.root]
  if (!turn || turn.generation !== generation || typeof turn.policy !== "object") return false
  data.jobs[id] = step(job, "start")
  return save()
}

// Compare the registered executor itself. A same-name user tool cannot become
// an allowed tool by replacing a builtin in the registry.
const builtins = new WeakMap<object, string>()
const desktopImages = new WeakMap<object, string>()
export function register<I extends Tool.ValueSchema<any>, O extends Tool.ValueSchema<any> | undefined = undefined,
    CI extends Tool.ValueSchema<any> = I, CO extends Tool.ValueSchema<any> | undefined = O>(
    editor: ToolEditor, tool: Tool.Info<I, O, CI, CO>, mcp?: { server: string; attached?: boolean }) {
  if (!mcp) builtins.set(tool.execute, tool.name)
  else if (mcp.attached && mcp.server === "rune" && ["koda_generate_image", "koda_edit_image"].includes(tool.name)) {
    desktopImages.set(tool.execute, "rune_" + tool.name)
  }
  editor.add(tool)
}
export function permitted(name: string, execute: object, role: "child" | "root" | "solo") {
  if (role !== "child" && desktopImages.get(execute) === name) return true
  if (builtins.get(execute) !== name) return false
  if (["grep", "glob", "read"].includes(name)) return true
  if (role === "child") return false
  return ["patch", "edit", "write", "generate_video", "generate_image"].includes(name) || (role === "root" && name === "subagent")
}
export const review = "Work directly. Verify any background evidence and disclose incomplete or failed work. Do not delegate again. Respect permission refusals."
export const instructions = "The user selected Ultra and explicitly requests optional delegation for this task only. Respect any instruction against delegation and all project and permission rules. Handle simple or dependent work directly. For independent work use only the subagent tool, up to two starts total and two concurrent. Use explore for locating evidence, general for analysis. Children are read-only and have at most 12 steps. Specify the goal, scope, dependencies, constraints, deliverable and verification. Share only necessary context. Keep edits and integration here. Do not choose another model. Wait for background reports without polling, check the evidence and disclose any unfinished work. Stop assigning work on refusal, rate limits or exhausted budget."
