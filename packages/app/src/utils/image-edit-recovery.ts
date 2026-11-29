import { Schema } from "effect"

const decode = Schema.decodeUnknownOption(Schema.fromJsonString(Schema.Array(Schema.String.check(Schema.isUUID()))))

// Only opaque request IDs are retained, never source images, masks, prompts, or credentials.
export function imageEditRecovery(key: string, storage: Pick<Storage, "getItem" | "setItem" | "removeItem">) {
  const read = () => {
    try {
      const value = decode(storage.getItem(key))
      return value._tag === "Some" ? value.value : []
    } catch {
      return []
    }
  }
  const write = (ids: readonly string[]) => {
    try {
      if (!ids.length) return storage.removeItem(key)
      storage.setItem(key, JSON.stringify(ids))
    } catch {
      // Browser storage may be disabled. This must not cancel an admitted request.
    }
  }
  return {
    read,
    add: (id: string) => write([...new Set([...read(), id])]),
    remove: (id: string) => write(read().filter((value) => value !== id)),
  }
}
