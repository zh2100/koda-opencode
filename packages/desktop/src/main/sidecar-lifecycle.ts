type Listener = { stop: () => Promise<void> }

export function createSidecarLifecycle() {
  let current: Listener | undefined
  let pending = Promise.resolve()
  let closing = false

  // Stop must wait even if startup/restart has not handed us its listener yet.
  function enqueue<T>(work: () => Promise<T>) {
    const result = pending.then(work)
    pending = result.then(
      () => {},
      () => {},
    )
    return result
  }

  async function stop() {
    if (!current) return
    await current.stop()
    current = undefined
  }

  return {
    start<T>(launch: () => Promise<T>, listener: (result: T) => Listener) {
      return enqueue(async () => {
        await stop()
        if (closing) throw new Error("Desktop is shutting down")
        const result = await launch()
        current = listener(result)
        return result
      })
    },
    stop: () => enqueue(stop),
    close() {
      closing = true
      return enqueue(stop)
    },
  }
}

export function deferQuit(stop: () => Promise<void>, quit: () => void, report: (error: unknown) => void) {
  let phase: "running" | "stopping" | "ready" = "running"
  return (event: { preventDefault(): void }) => {
    if (phase === "ready") return
    event.preventDefault()
    if (phase === "stopping") return
    phase = "stopping"
    // Electron does not wait for promises returned by before-quit listeners.
    void stop()
      .catch(report)
      .finally(() => {
        phase = "ready"
        quit()
      })
  }
}
