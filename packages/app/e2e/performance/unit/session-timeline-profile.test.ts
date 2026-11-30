import { expect, test } from "bun:test"
import { mkdtemp, readFile, rm } from "node:fs/promises"
import os from "node:os"
import path from "node:path"
import { writeTimelineCPUProfile } from "../timeline/session-timeline-profile"

test("retains the complete CPU profile, including cold frames and sample timing", async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), "opencode-cpu-profile-"))
  try {
    const profile = {
      nodes: Array.from({ length: 60 }, (_, index) => ({
        id: index + 1,
        callFrame: { functionName: `frame-${index}`, url: "fixture.js", lineNumber: index, columnNumber: 0 },
        hitCount: 1,
        children: index < 59 ? [index + 2] : [],
      })),
      startTime: 1234,
      endTime: 2345,
      samples: [1, 60, 2, 60],
      timeDeltas: [10, 20, 30, 40],
    }
    const file = await writeTimelineCPUProfile(path.join(root, "nested"), profile)
    expect(file).toEndWith(".cpuprofile")
    expect(JSON.parse(await readFile(file, "utf8"))).toEqual(profile)
  } finally {
    await rm(root, { recursive: true, force: true })
  }
})

test("keeps repeated captures as separate files without replacing the earlier profile", async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), "opencode-cpu-profile-"))
  try {
    const first = await writeTimelineCPUProfile(root, { samples: [1] })
    const second = await writeTimelineCPUProfile(root, { samples: [2] })
    expect(second).not.toBe(first)
    expect(JSON.parse(await readFile(first, "utf8"))).toEqual({ samples: [1] })
    expect(JSON.parse(await readFile(second, "utf8"))).toEqual({ samples: [2] })
  } finally {
    await rm(root, { recursive: true, force: true })
  }
})
