import { describe, expect, test } from "bun:test"
import { mkdir, mkdtemp, readdir, rm } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { createMemo, createRoot } from "solid-js"
import { createStore } from "solid-js/store"
import { joinProjectPath, projectDirectory, projectNameInvalid } from "./project-path"

describe("project-path", () => {
  test("joins unix and windows parents", () => {
    expect(joinProjectPath("/home/luke/Projects", "demo")).toBe("/home/luke/Projects/demo")
    expect(joinProjectPath("D:\\Projects\\", "demo")).toBe("D:\\Projects\\demo")
  })

  test("rejects empty and illegal names", () => {
    expect(projectNameInvalid("")).toBe("name")
    expect(projectNameInvalid("  ")).toBe("name")
    expect(projectNameInvalid("a/b")).toBe("invalid")
    expect(projectNameInvalid("ok")).toBeUndefined()
  })

  test("suggests a named directory only when no location has been specified", () => {
    expect(projectDirectory({ home: "/home/luke", name: "", location: "" })).toBe("/home/luke")
    expect(projectDirectory({ home: "/home/luke", name: " demo ", location: "" })).toBe("/home/luke/demo")
    expect(projectDirectory({ home: "D:\\Projects\\", name: "demo", location: "" })).toBe("D:\\Projects\\demo")
  })

  test("uses selected or typed locations as the exact project directory", () => {
    for (const location of [
      "/home/luke/Projects/demo",
      "/home/luke/Projects/another-folder/",
      "D:\\Projects\\demo",
      "D:/Projects/项目 文件夹/",
      "\\\\server\\share\\demo",
      "/",
      "D:\\",
    ]) {
      expect(projectDirectory({ home: "/home/luke", name: "demo", location })).toBe(location)
      expect(projectDirectory({ home: "/home/luke", name: "renamed", location })).toBe(location)
    }
  })

  test("keeps an explicit directory when the project name changes and restores defaults when cleared", () => {
    createRoot((dispose) => {
      try {
        const [store, setStore] = createStore({ name: "demo", location: "" })
        const directory = createMemo(() => projectDirectory({ home: "D:\\Projects", ...store }))
        expect(directory()).toBe("D:\\Projects\\demo")
        setStore("location", "D:\\Chosen\\项目 文件夹")
        expect(directory()).toBe("D:\\Chosen\\项目 文件夹")
        setStore("name", "renamed")
        expect(directory()).toBe("D:\\Chosen\\项目 文件夹")
        setStore("location", "")
        expect(directory()).toBe("D:\\Projects\\renamed")
      } finally {
        dispose()
      }
    })
  })

  test("creating the selected project directory does not create a nested named folder", async () => {
    const home = await mkdtemp(join(tmpdir(), "opencode-project-path-"))
    try {
      const location = join(home, "chosen-project")
      const directory = projectDirectory({ home, name: "another-name", location })
      await mkdir(directory, { recursive: true })
      expect(directory).toBe(location)
      expect(await readdir(home)).toEqual(["chosen-project"])
      expect(await readdir(location)).toEqual([])
      await mkdir(projectDirectory({ home, name: "renamed", location }), { recursive: true })
      expect(await readdir(location)).toEqual([])
    } finally {
      await rm(home, { recursive: true, force: true })
    }
  })
})
