import path from "path"
import { fileURLToPath } from "url"

const __filename = fileURLToPath(import.meta.url)
const __dirname = path.dirname(__filename)
const dir = path.resolve(__dirname, "..")

process.chdir(dir)

// Vendored models.dev catalog (a244d82aba); building a CLI must not fetch a catalog.
export const modelsData = await Bun.file(new URL("../../core/models-api.json", import.meta.url)).text()
