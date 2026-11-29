import { expect } from "bun:test"
import path from "node:path"
import { DateTime, Deferred, Effect, Fiber, Layer } from "effect"
import { HttpClient } from "effect/unstable/http"
import { Relay } from "@opencode-ai/schema/relay"
import { Model } from "@opencode-ai/schema/model"
import { AppNodeBuilder } from "../src/effect/app-node-builder"
import { makeLocationNode } from "../src/effect/app-node"
import { LayerNode } from "../src/effect/layer-node"
import { LayerNodePlatform } from "../src/effect/app-node-platform"
import { Catalog } from "../src/catalog"
import { Credential } from "../src/credential"
import { EventV2 } from "../src/event"
import { Global } from "../src/global"
import { Location } from "../src/location"
import { ModelV2 } from "../src/model"
import { PluginInternal } from "../src/plugin/internal"
import { PluginV2 } from "../src/plugin"
import { ProviderV2 } from "../src/provider"
import { ProjectV2 } from "../src/project"
import { RelayAuth } from "../src/relay-auth"
import { RelayCatalog } from "../src/relay-catalog"
import { RelaySecretStore } from "../src/relay-secret-store"
import { AbsolutePath } from "../src/schema"
import { SessionV2 } from "../src/session"
import { SessionRunnerModel } from "../src/session/runner/model"
import { randomUUID } from "node:crypto"
import { FSUtil } from "../src/fs-util"
import { EffectFlock } from "../src/util/effect-flock"
import { RipgrepBinary } from "../src/ripgrep/binary"
import { location } from "./fixture/location"
import { tmpdir } from "./fixture/tmpdir"
import { testEffect } from "./lib/effect"

const blockedHttp = Layer.succeed(
  HttpClient.HttpClient,
  HttpClient.make(() => Effect.die("Network disabled for model initialization diagnostic")),
)

testEffect(Layer.empty).live(
  "waits for actual outer-batch materialization and preserves credential stages and rotation",
  () =>
    Effect.acquireUseRelease(
      Effect.promise(() => tmpdir()),
      (tmp) =>
        Effect.gen(function* () {
          const values = new Map<string, string>()
          const mode = { unavailable: false, reads: 0 }
          const system: RelaySecretStore.SystemSecrets = {
            get: async ({ name }) => {
              mode.reads++
              if (mode.unavailable) throw new Error("isolated storage unavailable")
              return values.get(name) ?? null
            },
            set: async ({ name, value }) => {
              values.set(name, value)
            },
            delete: async ({ name }) => values.delete(name),
          }
          const globalLayer = AppNodeBuilder.build(LayerNode.group([RelayCatalog.node, RelayAuth.node]), [
            [Global.node, Global.layerWith({ data: path.join(tmp.path, "data") })],
            [
              RelaySecretStore.node,
              RelaySecretStore.makeLayer(system).pipe(
                Layer.provide(
                  AppNodeBuilder.build(LayerNode.group([FSUtil.node, EffectFlock.node]), [
                    [Global.node, Global.layerWith({ data: path.join(tmp.path, "data") })],
                  ]),
                ),
                Layer.provide(Global.layerWith({ data: path.join(tmp.path, "data") })),
              ),
            ],
            [LayerNodePlatform.httpClient, blockedHttp],
          ])
          yield* Effect.scoped(
            Effect.gen(function* () {
              const auth = yield* RelayAuth.Service
              const relay = yield* RelayCatalog.Service
              const vendor = Relay.VendorID.make("gpt")
              yield* auth.setVendor({
                id: vendor,
                name: "Diagnostic",
                baseURL: "http://127.0.0.1:1/v1",
                key: "isolated-diagnostic-key",
                createOnly: true,
                operationId: randomUUID(),
                revision: (yield* auth.get()).revision,
              })
              yield* relay.setVisibility({ vendorId: vendor, modelId: Model.ID.make("gpt-6.1-sol"), visible: true })
              const ref = Location.Ref.make({ directory: AbsolutePath.make(tmp.path) })
              const session = SessionV2.Info.make({
                id: SessionV2.ID.make("ses_diagnostic"),
                projectID: ProjectV2.ID.global,
                title: "diagnostic",
                model: {
                  id: RelayCatalog.modelID(vendor, "gpt-6.1-sol"),
                  providerID: ProviderV2.ID.leidiandonghua,
                  variant: ModelV2.VariantID.make("high"),
                },
                cost: 0,
                tokens: { input: 0, output: 0, reasoning: 0, cache: { read: 0, write: 0 } },
                time: { created: DateTime.makeUnsafe(0), updated: DateTime.makeUnsafe(0) },
                location: ref,
              })
              const materializing = yield* Deferred.make<void>()
              const release = yield* Deferred.make<void>()
              const observed = { pending: true, transforms: 0, resolved: 0 }
              const catalog = makeLocationNode({
                service: Catalog.Service,
                layer: Layer.effect(
                  Catalog.Service,
                  Effect.gen(function* () {
                    const service = yield* Catalog.Service
                    return Catalog.Service.of({
                      ...service,
                      transform: (update) =>
                        service.transform((draft) =>
                          Effect.gen(function* () {
                            if (observed.pending) {
                              observed.transforms++
                              yield* Deferred.succeed(materializing, undefined)
                              yield* Deferred.await(release)
                            }
                            const result = update(draft)
                            if (Effect.isEffect(result)) yield* result
                          }),
                        ),
                    })
                  }),
                ).pipe(Layer.provide(Catalog.locationLayer)),
                deps: [EventV2.node, Credential.node, Location.node, RelayCatalog.node],
              })
              const layer = AppNodeBuilder.build(
                LayerNode.group([PluginInternal.node, PluginV2.node, Catalog.node, SessionRunnerModel.node]),
                [
                  [Catalog.node, catalog],
                  [Global.node, Global.layerWith({ data: path.join(tmp.path, "data") })],
                  [RelayAuth.node, Layer.succeed(RelayAuth.Service, auth)],
                  [RelayCatalog.node, Layer.succeed(RelayCatalog.Service, relay)],
                  [Location.node, Layer.succeed(Location.Service, Location.Service.of(location(ref)))],
                  [LayerNodePlatform.httpClient, blockedHttp],
                  [
                    RipgrepBinary.node,
                    Layer.succeed(RipgrepBinary.Service, {
                      filepath: Effect.fail(new Error("Ripgrep disabled in diagnostic")),
                    }),
                  ],
                ],
              )
              yield* Effect.gen(function* () {
                const resolver = yield* SessionRunnerModel.Service
                const plugin = yield* PluginV2.Service
                yield* Deferred.await(materializing)
                // Registration is already complete, but the real outer State.batch has not published.
                yield* plugin.wait(PluginV2.ID.make("leidiandonghua"))
                const pending = yield* Effect.forEach(
                  [session, { ...session, model: undefined }],
                  (input) => resolver.resolve(input).pipe(Effect.tap(() => Effect.sync(() => observed.resolved++))),
                  { concurrency: "unbounded" },
                ).pipe(Effect.forkScoped)
                yield* Effect.yieldNow
                expect(observed.resolved).toBe(0)
                observed.pending = false
                yield* Deferred.succeed(release, undefined)
                expect((yield* Fiber.join(pending)).map((model) => model.id.toString())).toEqual([
                  "gpt-6.1-sol",
                  "gpt-6.1-sol",
                ])
                expect(observed.transforms).toBe(1)
                expect((yield* resolver.resolve(session)).id.toString()).toBe("gpt-6.1-sol")
                mode.unavailable = true
                const visible = (yield* auth.get()).vendors.find((vendor) => vendor.id === "gpt")
                const authError = yield* auth.resolve(vendor).pipe(Effect.flip)
                const maskedError = yield* resolver.resolve(session).pipe(Effect.flip)
                expect(visible?.hasKey).toBe(true)
                expect(authError.info.code).toBe("SECRET_STORE_UNAVAILABLE")
                expect(maskedError).toMatchObject({ _tag: "Relay.AuthError", stage: "system-secret" })
                mode.unavailable = false
                expect((yield* resolver.resolve(session)).id.toString()).toBe("gpt-6.1-sol")

                const signingFile = path.join(tmp.path, "data", "relay-auth-receipt-key.json")
                const signingContent = yield* Effect.promise(() => Bun.file(signingFile).text())
                yield* Effect.promise(() => Bun.file(signingFile).delete())
                const readsBefore = mode.reads
                const receiptError = yield* auth.resolve(vendor).pipe(Effect.flip)
                const receiptMasked = yield* resolver.resolve(session).pipe(Effect.flip)
                expect(receiptError.info.code).toBe("SECRET_STORE_UNAVAILABLE")
                expect(receiptMasked).toMatchObject({ _tag: "Relay.AuthError", stage: "receipt-key" })
                expect(mode.reads).toBe(readsBefore)
                expect(values.size).toBe(1)
                yield* Effect.promise(() => Bun.write(signingFile, signingContent))
                expect((yield* resolver.resolve(session)).id.toString()).toBe("gpt-6.1-sol")

                const revision = (yield* auth.get()).revision
                yield* auth.setVendor({ id: vendor, key: "isolated-rotated-key", revision })
                expect((yield* auth.resolve(vendor)).key).toBe("isolated-rotated-key")
                expect((yield* resolver.resolve(session)).id.toString()).toBe("gpt-6.1-sol")
                expect(values.size).toBe(1)
              }).pipe(Effect.provide(layer))
            }),
          ).pipe(Effect.provide(globalLayer))
        }),
      (tmp) => Effect.promise(() => tmp[Symbol.asyncDispose]()),
    ),
  30000,
)
