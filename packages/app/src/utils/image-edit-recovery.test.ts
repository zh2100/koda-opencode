import { expect, test } from "bun:test"
import { imageEditRecovery } from "./image-edit-recovery"

test("recovers separate confirmations without persisting image or credential payloads", () => {
  const values = new Map<string, string>()
  const storage = {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => {
      values.set(key, value)
    },
    removeItem: (key: string) => {
      values.delete(key)
    },
  }
  const first = crypto.randomUUID()
  const second = crypto.randomUUID()
  const original = imageEditRecovery("server:session", storage)
  original.add(first)
  original.add(first)
  original.add(second)
  expect(imageEditRecovery("server:session", storage).read()).toEqual([first, second])
  expect(imageEditRecovery("other:session", storage).read()).toEqual([])
  original.remove(first)
  expect(original.read()).toEqual([second])
  original.remove(second)
  expect(values.size).toBe(0)
})

test("corrupt or unavailable storage does not block editing", () => {
  const recovery = imageEditRecovery("key", {
    getItem: () => "invalid",
    setItem: () => {
      throw new Error("disabled")
    },
    removeItem: () => {
      throw new Error("disabled")
    },
  })
  expect(recovery.read()).toEqual([])
  expect(() => recovery.add(crypto.randomUUID())).not.toThrow()
  expect(() => recovery.remove(crypto.randomUUID())).not.toThrow()
})
