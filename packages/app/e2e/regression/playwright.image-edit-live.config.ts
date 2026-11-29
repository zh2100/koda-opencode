import config from "../../playwright.config"
import path from "node:path"

const port = Number(process.env.IMAGE_ACCEPTANCE_PORT ?? 3029)

export default {
  ...config,
  testDir: ".",
  testMatch: "masked-image-edit-live.spec.ts",
  testIgnore: [],
  workers: 1,
  fullyParallel: false,
  webServer: {
    cwd: path.resolve(import.meta.dirname, "../.."),
    command: "bun run build && bun --preload ../server/test/preload.ts ../server/test/fixture/image-edit-acceptance.ts",
    url: `http://127.0.0.1:${port}/__acceptance`,
    reuseExistingServer: false,
    timeout: 180_000,
  },
  use: { ...config.use, baseURL: `http://127.0.0.1:${port}` },
}
