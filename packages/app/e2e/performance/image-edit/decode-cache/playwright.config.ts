import { defineConfig } from "@playwright/test"

const port = Number(process.env.DECODE_CACHE_PORT ?? 48183)
const variant = process.env.DECODE_CACHE_BROWSER ?? "bundled-default"
if (
  !["bundled-default", "bundled-d3d11", "bundled-full-d3d11", "chrome-d3d11", "chrome-software", "chrome-cpu"].includes(
    variant,
  )
)
  throw new Error("Invalid decode cache browser variant")

export default defineConfig({
  testDir: ".",
  testMatch: "decode-cache.manual.ts",
  workers: 1,
  fullyParallel: false,
  retries: 0,
  timeout: 600_000,
  expect: { timeout: 10_000 },
  reporter: "line",
  webServer: {
    command: "bun run ./server.ts",
    cwd: import.meta.dirname,
    url: `http://127.0.0.1:${port}`,
    reuseExistingServer: false,
  },
  use: {
    channel: variant === "bundled-full-d3d11" ? "chromium" : variant.startsWith("chrome-") ? "chrome" : undefined,
    launchOptions: {
      args: variant.endsWith("d3d11")
        ? ["--use-angle=d3d11"]
        : variant === "chrome-cpu"
          ? ["--disable-gpu", "--disable-gpu-rasterization", "--use-angle=swiftshader"]
          : variant === "chrome-software"
            ? ["--disable-gpu", "--use-angle=swiftshader"]
            : [],
    },
    baseURL: `http://127.0.0.1:${port}`,
    viewport: { width: 1280, height: 720 },
    trace: "off",
    video: "off",
    screenshot: "only-on-failure",
  },
})
