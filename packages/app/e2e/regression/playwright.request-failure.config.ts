import config from "../../playwright.config"

const port = Number(process.env.PLAYWRIGHT_PORT ?? 48174)
process.env.PLAYWRIGHT_SERVER_PORT = String(port)

export default {
  ...config,
  testDir: ".",
  testMatch: "session-request-failure.spec.ts",
  workers: 1,
  fullyParallel: false,
  retries: 0,
  webServer: {
    ...config.webServer,
    command: `bun run build && bun run serve -- --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}`,
    reuseExistingServer: false,
  },
  use: { ...config.use, baseURL: `http://127.0.0.1:${port}` },
}
