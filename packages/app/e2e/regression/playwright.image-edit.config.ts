import config from "../../playwright.config"

const port = Number(process.env.PLAYWRIGHT_PORT ?? 3017)
process.env.PLAYWRIGHT_PORT = String(port)
process.env.PLAYWRIGHT_SERVER_PORT = String(port)

export default {
  ...config,
  testDir: ".",
  testMatch: "masked-image-edit.spec.ts",
  workers: 1,
  fullyParallel: false,
  webServer: {
    ...config.webServer,
    command: `bun run build && bun run serve -- --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}`,
    reuseExistingServer: false,
  },
  use: { ...config.use, baseURL: `http://127.0.0.1:${port}` },
}
