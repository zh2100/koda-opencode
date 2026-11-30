import { expect } from "bun:test"
import { Effect, Option } from "effect"
import { LayerNode } from "@opencode-ai/core/effect/layer-node"
import { Account } from "../../src/account/account"
import { AccountRepo } from "../../src/account/repo"
import { AccessToken, AccountID, OrgID, RefreshToken } from "../../src/account/schema"
import { testEffect } from "../lib/effect"

const it = testEffect(LayerNode.compile(LayerNode.group([Account.node, AccountRepo.node])))
it.live("ignores an expired saved account without mutating it or requiring an HTTP client", () => Effect.gen(function* () {
  const repo = yield* AccountRepo.Service
  const service = yield* Account.Service
  const id = AccountID.make("offline-test")
  const org = OrgID.make("old-org")
  yield* repo.persistAccount({ id, email: "account@example.test", url: "https://opencode.ai/console", expiry: 1, accessToken: AccessToken.make("old"), refreshToken: RefreshToken.make("expired"), orgID: Option.some(org) })
  const before = yield* repo.getRow(id)
  expect(yield* service.active()).toEqual(Option.none())
  expect(yield* service.activeOrg()).toEqual(Option.none())
  expect(yield* service.token(id)).toEqual(Option.none())
  expect(yield* service.config(id, org)).toEqual(Option.none())
  expect(yield* service.list()).toEqual([])
  expect((yield* Effect.flip(service.login("https://opencode.ai"))).message).toContain("disabled")
  expect(yield* repo.getRow(id)).toEqual(before)
}))
