import { createMemo } from "solid-js"
import type { PolledHealth } from "@/utils/server-health"
import { useGlobal } from "@/context/global"
import { ServerConnection, useServer } from "@/context/server"

const closed = {
  relayCoreUi: false,
  relayLayout: false,
  relaySkills: false,
  relayMcp: false,
  scheduledTasks: false,
}

const offlineLayout = { ...closed, relayLayout: true }

export function relayGatesForHealth(health?: PolledHealth) {
  return health?.gates ?? (health?.offlineRelayLayout ? offlineLayout : closed)
}

export function useRelayGates() {
  const server = useServer()
  const global = useGlobal()
  return createMemo(() => {
    const conn = server.current
    if (!conn) return closed
    return relayGatesForHealth(global.servers.health[ServerConnection.key(conn)])
  })
}
