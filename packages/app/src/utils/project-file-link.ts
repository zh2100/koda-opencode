// Resolve against the project, never the renderer URL. File URLs preserve literal
// spaces, Unicode, # and % in directory names without depending on the host OS.
export function projectFileLink(href: string, directory: string) {
  if (!href || href.startsWith("#") || href.startsWith("?") || /[\u0000-\u001f\u007f]/.test(href)) return
  const root = directory.replaceAll("\\", "/")
  const windows = /^[a-z]:\//i.test(root)
  if (!windows && !root.startsWith("/")) return
  if (root.startsWith("//")) return
  const base = new URL(
    `file://${windows ? "/" : ""}${root
      .split("/")
      .map(encodeURIComponent)
      .join("/")
      .replace(/^([a-z])%3A/i, "$1:")}${root.endsWith("/") ? "" : "/"}`,
  )
  const value = href.replaceAll("\\", "/")
  if (value.startsWith("//")) return
  if (/^[a-z][a-z\d+.-]*:/i.test(value) && !/^file:/i.test(value) && !/^[a-z]:\//i.test(value)) return
  if (/%(?:2f|5c|00)/i.test(value)) return
  const target = /^[a-z]:\//i.test(value) ? `file:///${value}` : value
  if (!URL.canParse(target, base)) return
  const url = new URL(target, base)
  if (url.protocol !== "file:" || url.hostname || url.username || url.password) return
  // Do not open paths outside this project, UNC shares, device paths, or NTFS streams.
  const path = decodePath(url.pathname)
  const parent = decodePath(base.pathname)
  if (!path || !parent || path.includes("\\") || /[\u0000-\u001f\u007f]/.test(path)) return
  if (path.replace(/^\/[a-z]:/i, "").includes(":")) return
  if (
    windows &&
    path
      .slice(4)
      .split("/")
      .some((part) => /[<>"|?*]|[. ]$|^(?:con|prn|aux|nul|com[0-9]|lpt[0-9])(?:\.|$)/i.test(part))
  )
    return
  if (!(windows ? path.toLowerCase().startsWith(parent.toLowerCase()) : path.startsWith(parent))) return
  url.search = ""
  url.hash = ""
  return url.href
}

export function openProjectFileLink(
  href: string,
  directory: string,
  local: boolean,
  open?: (url: string) => void,
  unavailable?: () => void,
) {
  const url = projectFileLink(href, directory)
  if (!url) return false
  // Remote and WSL paths must never be opened on the desktop host.
  // Only document/media formats are eligible, never executables, scripts or shortcuts.
  if (
    local &&
    open &&
    /\.(?:html?|pdf|png|jpe?g|gif|webp|avif|bmp|txt|md|json|csv|log|mp[34]|wav|ogg|webm|mov)$/i.test(
      new URL(url).pathname,
    )
  ) {
    open(url)
    return true
  }
  unavailable?.()
  return true
}

function decodePath(value: string) {
  try {
    return decodeURIComponent(value)
  } catch {
    return undefined
  }
}
