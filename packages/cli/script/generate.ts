// Vendored models.dev catalog (a244d82aba); building a CLI must not fetch a catalog.
export const modelsData = await Bun.file(new URL("../../core/models-api.json", import.meta.url)).text()
