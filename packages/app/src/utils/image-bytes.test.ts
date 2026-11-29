import { describe, expect, test } from "bun:test"
import { imageBytes } from "./image-bytes"

describe("imageBytes", () => {
  test("preserves every byte value and empty input", () => {
    const bytes = new Uint8Array(Array.from({ length: 256 }, (_, index) => index))
    expect(imageBytes(Buffer.from(bytes).toString("base64"))).toEqual(bytes)
    expect(imageBytes("")).toEqual(new Uint8Array())
  })

  test("preserves a large receipt without truncating its tail", () => {
    const bytes = new Uint8Array(5 * 1024 * 1024 + 7)
    for (let index = 0; index < bytes.length; index++) bytes[index] = (index * 31 + 17) % 256
    expect(imageBytes(Buffer.from(bytes).toString("base64"))).toEqual(bytes)
  })

  test("rejects malformed Base64 instead of displaying corrupted bytes", () => {
    expect(() => imageBytes("not valid base64!")).toThrow()
  })
})
