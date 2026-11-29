import { expect, type CDPSession, type TestInfo } from "@playwright/test"
import { open, rename, writeFile } from "node:fs/promises"

// Diagnostic tail only: memory-infra and pressure alter allocation/reclamation behavior.
export async function diagnoseReceiptNativeMemory(
  session: CDPSession,
  testInfo: TestInfo,
  observe: (phase: string) => Promise<void>,
  stages: { phase: string; prepare?: () => Promise<void>; pressure?: boolean }[] = [
    { phase: "native-before" },
    { phase: "native-repeat" },
    { phase: "native-pressure", pressure: true },
  ],
) {
  const file = testInfo.outputPath("receipt-native-memory.json")
  const dumps: { phase: string; timestamp: string; dumpGuid: string; success: boolean }[] = []
  await session.send("Tracing.start", {
    transferMode: "ReturnAsStream",
    traceConfig: {
      excludedCategories: ["*"],
      includedCategories: ["disabled-by-default-memory-infra"],
      recordMode: "recordUntilFull",
    },
  })
  try {
    for (const stage of stages) {
      await stage.prepare?.()
      if (stage.pressure) await session.send("Memory.simulatePressureNotification", { level: "critical" })
      await observe(stage.phase)
      const dump = await session.send("Tracing.requestMemoryDump", { deterministic: true, levelOfDetail: "detailed" })
      dumps.push({ phase: stage.phase, timestamp: new Date().toISOString(), ...dump })
      await writeFile(testInfo.outputPath("receipt-native-dumps.json"), JSON.stringify(dumps, null, 2) + "\n")
      expect(dump.success).toBe(true)
    }
  } finally {
    const complete = new Promise<{ stream?: string; dataLossOccurred: boolean }>((resolve) =>
      session.once("Tracing.tracingComplete", resolve),
    )
    await session.send("Tracing.end")
    const result = await complete
    if (!result.stream) throw new Error("Native memory trace stream missing")
    const output = await open(`${file}.partial`, "wx")
    try {
      while (true) {
        const chunk = await session.send("IO.read", { handle: result.stream })
        if (chunk.base64Encoded) await output.write(Buffer.from(chunk.data, "base64"))
        if (!chunk.base64Encoded) await output.write(chunk.data)
        if (chunk.eof) break
      }
    } finally {
      await output.close()
      await session.send("IO.close", { handle: result.stream })
    }
    if (result.dataLossOccurred) throw new Error("Native memory trace lost data; partial capture retained")
    await rename(`${file}.partial`, file)
    await testInfo.attach("receipt-native-memory", { path: file, contentType: "application/json" })
  }
}
