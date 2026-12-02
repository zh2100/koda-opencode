import { describe, expect, test } from "bun:test"
import { openProjectFileLink, projectFileLink } from "./project-file-link"

describe("projectFileLink", () => {
  test.each([
    "鹈鹕骑自行车3D.html",
    "./鹈鹕骑自行车3D.html",
    "%E9%B9%88%E9%B9%95%E9%AA%91%E8%87%AA%E8%A1%8C%E8%BD%A63D.html",
    "file:///D:/测试/鹈鹕骑自行车3D.html",
    "D:\\测试\\鹈鹕骑自行车3D.html",
  ])("resolves %s against the Windows project", (href) => {
    expect(projectFileLink(href, "D:\\测试")).toBe(new URL("file:///D:/测试/鹈鹕骑自行车3D.html").href)
  })

  test("preserves literal directory characters and strips URL fragments", () => {
    expect(projectFileLink("preview.html?view=1#scene", "D:\\测试 #100%\\作品")).toBe(
      new URL("file:///D:/测试%20%23100%25/作品/preview.html").href,
    )
  })

  test("resolves POSIX files and normalizes nested relative paths", () => {
    expect(projectFileLink("./build/../预览.html", "/home/project")).toBe(
      new URL("file:///home/project/预览.html").href,
    )
    expect(projectFileLink("../preview.html", "/home/project")).toBeUndefined()
    expect(projectFileLink("/home/project-other/preview.html", "/home/project")).toBeUndefined()
    expect(projectFileLink("/home/Project/preview.html", "/home/project")).toBeUndefined()
  })

  test("supports filesystem roots, trailing separators and Windows path casing", () => {
    expect(projectFileLink("preview.html", "/")).toBe("file:///preview.html")
    expect(projectFileLink("preview.html", "D:\\")).toBe("file:///D:/preview.html")
    expect(projectFileLink("preview.html", "D:\\测试\\")).toBe(new URL("file:///D:/测试/preview.html").href)
    expect(projectFileLink("file:///d:/测试/preview.html", "D:\\测试")).toBe(
      new URL("file:///d:/测试/preview.html").href,
    )
  })

  test("opens only on a local desktop and consumes remote file links without navigating", () => {
    const opened: string[] = []
    const open = (url: string) => opened.push(url)
    expect(openProjectFileLink("preview.html", "D:\\测试", true, open)).toBe(true)
    expect(opened).toEqual([new URL("file:///D:/测试/preview.html").href])
    expect(openProjectFileLink("preview.html", "D:\\测试", false, open)).toBe(true)
    expect(openProjectFileLink("preview.html", "D:\\测试", true)).toBe(true)
    expect(openProjectFileLink("https://example.com", "D:\\测试", true, open)).toBe(false)
    expect(opened).toHaveLength(1)
  })

  test.each([
    "payload.exe",
    "install.cmd",
    "launch.ps1",
    "script.js",
    "page.hta",
    "shortcut.lnk",
    "site.url",
    "app.app",
    "run.sh",
    "no-extension",
  ])("does not launch %s from chat", (href) => {
    const opened: string[] = []
    const failures: string[] = []
    expect(
      openProjectFileLink(
        href,
        "D:\\测试",
        true,
        (url) => opened.push(url),
        () => failures.push(href),
      ),
    ).toBe(true)
    expect(opened).toEqual([])
    expect(failures).toEqual([href])
  })

  test("reports an unavailable opener without navigating to a renderer-relative path", () => {
    const failures: boolean[] = []
    expect(openProjectFileLink("preview.html", "D:\\测试", false, undefined, () => failures.push(true))).toBe(true)
    expect(openProjectFileLink("preview.html", "D:\\测试", true, undefined, () => failures.push(true))).toBe(true)
    expect(failures).toEqual([true, true])
  })

  test.each([
    "https://example.com/demo.html",
    "http://localhost:3000/demo.html",
    "mailto:test@example.com",
    "javascript:alert(1)",
    "data:text/html,hello",
    "oc://renderer/demo.html",
    "#scene",
    "?view=1",
    "../private.html",
    "%2e%2e/private.html",
    "D:/测试-other/demo.html",
    "file://example.com/share/demo.html",
    "//example.com/share/demo.html",
    "\\\\example.com\\share\\demo.html",
    "file:///C:/private.html",
    "demo.html:stream",
    "folder%2f..%2fprivate.html",
    "folder%5c..%5cprivate.html",
    "demo%00.html",
    "demo%XX.html",
    "demo\n.html",
    "file:///D:/测试/dir%20/preview.html",
    "file:///D:/测试/dir./preview.html",
    "file:///D:/测试/nul.html",
    "file:///D:/测试/COM1.txt",
    "file:///D:/测试/dir%3F/preview.html",
    "file:///?/D:/测试/demo.html",
  ])("does not treat %s as a project file", (href) => {
    expect(projectFileLink(href, "D:\\测试")).toBeUndefined()
  })
})
