export function openMarkdownLink(event: MouseEvent, open?: (href: string) => boolean) {
  if (!open || event.defaultPrevented || event.button !== 0 || event.altKey) return
  if (!(event.target instanceof Element)) return
  const link = event.target.closest("a[href]")
  if (!(link instanceof HTMLAnchorElement) || !event.currentTarget) return
  if (!(event.currentTarget instanceof Element) || !event.currentTarget.contains(link)) return
  // .href is already relative to oc://renderer in Electron, losing the project context.
  if (!open(link.getAttribute("href") ?? "")) return
  event.preventDefault()
  event.stopPropagation()
}
