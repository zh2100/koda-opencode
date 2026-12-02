import { expect, test } from "bun:test"
import { createMarkdownParser } from "../../ui/src/context/marked-parser"
import { openMarkdownLink } from "../../session-ui/src/components/markdown-link"
import { openProjectFileLink, projectFileLink } from "../src/utils/project-file-link"
import { ServerConnection } from "../src/context/server"

test.each(["ltr", "rtl"])("opens a parsed relative project link without renderer navigation (%s)", async (dir) => {
  const root = document.createElement("div")
  root.dir = dir
  root.innerHTML = await createMarkdownParser((code) => code).parse("[打开作品](鹈鹕骑自行车3D.html)")
  const opened: string[] = []
  root.addEventListener("click", (event) =>
    openMarkdownLink(event, (href) => {
      return openProjectFileLink(href, "D:\\测试", true, (url) => opened.push(url))
    }),
  )
  const link = root.querySelector("a")
  expect(link).not.toBeNull()
  const label = document.createElement("span")
  label.textContent = "打开作品"
  link?.append(label)
  const event = new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 })
  label.dispatchEvent(event)
  expect(opened).toEqual([new URL("file:///D:/测试/鹈鹕骑自行车3D.html").href])
  expect(event.defaultPrevented).toBe(true)
})

test("does not open WSL, SSH or remote HTTP project paths on the desktop host", () => {
  const servers: ServerConnection.Any[] = [
    { type: "sidecar", variant: "wsl", distro: "Ubuntu", http: { url: "http://127.0.0.1:65400" } },
    { type: "ssh", host: "remote.example", http: { url: "http://127.0.0.1:65400" } },
    { type: "http", http: { url: "https://remote.example" } },
  ]
  const opened: string[] = []
  servers.forEach((server) => {
    expect(ServerConnection.local(server)).toBe(false)
    expect(
      openProjectFileLink("preview.html", "/home/project", ServerConnection.local(server), (url) => opened.push(url)),
    ).toBe(true)
  })
  expect(opened).toEqual([])
  expect(ServerConnection.local({ type: "sidecar", variant: "base", http: { url: "http://127.0.0.1:65400" } })).toBe(
    true,
  )
})

test.each(["https://example.com", "http://localhost:3000", "#scene"])("preserves normal navigation for %s", (href) => {
  const root = document.createElement("div")
  const link = document.createElement("a")
  link.setAttribute("href", href)
  root.append(link)
  root.addEventListener("click", (event) => openMarkdownLink(event, (value) => !!projectFileLink(value, "D:\\测试")))
  const event = new MouseEvent("click", { bubbles: true, cancelable: true })
  link.dispatchEvent(event)
  expect(event.defaultPrevented).toBe(false)
})

test("does not handle a prevented event or non-primary click", () => {
  const root = document.createElement("div")
  root.innerHTML = '<a href="preview.html">preview</a>'
  const opened: string[] = []
  root.addEventListener("click", (event) => openMarkdownLink(event, (href) => !!opened.push(href)))
  const prevented = new MouseEvent("click", { bubbles: true, cancelable: true })
  prevented.preventDefault()
  root.firstElementChild?.dispatchEvent(prevented)
  root.firstElementChild?.dispatchEvent(new MouseEvent("click", { bubbles: true, button: 1 }))
  expect(opened).toEqual([])
})

test.each([{ ctrlKey: true }, { metaKey: true }, { shiftKey: true }])(
  "consumes modified primary project clicks instead of opening renderer URLs (%j)",
  (modifiers) => {
    const root = document.createElement("div")
    root.innerHTML = '<a href="preview.html" target="_blank">preview</a>'
    const opened: string[] = []
    root.addEventListener("click", (event) =>
      openMarkdownLink(event, (href) => openProjectFileLink(href, "D:\\测试", true, (url) => opened.push(url))),
    )
    const event = new MouseEvent("click", { bubbles: true, cancelable: true, ...modifiers })
    root.firstElementChild?.dispatchEvent(event)
    expect(event.defaultPrevented).toBe(true)
    expect(opened).toEqual([new URL("file:///D:/测试/preview.html").href])
  },
)
