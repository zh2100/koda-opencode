#!/usr/bin/env node
// Local Debug builds only. Leave Cargo's Git checkout and the workspace lockfile untouched.
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

process.chdir(fileURLToPath(new URL("../", import.meta.url)));
const [command = "run", ...args] = process.argv.slice(2);
const timings = command !== "run" && args.length === 1 && args[0] === "--timings";
if (!["build", "check", "run"].includes(command) || (command !== "run" && args.length && !timings)) {
  throw new Error("Usage: node scripts/dev-streaming.mjs [build [--timings] | check [--timings] | run [desktop arguments...]]");
}

const patch = "scripts/rune-region.patch";
const cargo = ["--locked", "--offline", "--config", "scripts/dev-streaming.toml"];
const read = (path) => readFileSync(path, "utf8").replaceAll("\r\n", "\n");
const digest = (...parts) => createHash("sha256").update(parts.join("\0")).digest("hex");
const keyOf = (manifest) => createHash("sha256").update(manifest).update(read(patch)).digest("hex").slice(0, 16);
const root = "target/rune-streaming";
// Only cache discovery of the pinned Git source. Cargo still checks the lockfile, source
// files and dependency fingerprints on every invocation. Never accept a path from disk.
const inputs = digest(read(fileURLToPath(import.meta.url)), read("Cargo.toml"), read("Cargo.lock"),
  read(".cargo/config.toml"), read("scripts/dev-streaming.toml"), read(patch), process.platform, process.arch);
const index = `${root}/current`;

function cached() {
  if (!existsSync(index)) return;
  const match = read(index).match(/^([a-f0-9]{64}) ([a-f0-9]{16})$/);
  if (match?.[1] !== inputs) return;
  const dest = `${root}/${match[2]}`;
  const manifest = join(dest, "Cargo.toml");
  if (existsSync(manifest) && existsSync(join(dest, "src/lib.rs")) && keyOf(read(manifest)) === match[2]) return dest;
}

function publish(src, dest, manifest) {
  mkdirSync(root, { recursive: true });
  const temp = mkdtempSync(`${dest}-`).replaceAll("\\", "/");
  try {
    cpSync(src, temp, { recursive: true });
    writeFileSync(join(temp, "Cargo.toml"), manifest);
    execFileSync("git", ["apply", "-p3", `--directory=${temp}`, patch]);
    try {
      renameSync(temp, dest);
    } catch (error) {
      if (!existsSync(dest)) throw error; // Another build may have published the same copy.
    }
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}

function prepare() {
  const host = execFileSync("rustc", ["-vV"], { encoding: "utf8" }).match(/^host: (\S+)/m)[1];
  const metadata = JSON.parse(execFileSync("cargo", [
    "metadata", ...cargo, "--format-version", "1", "--filter-platform", host,
  ], { encoding: "utf8", maxBuffer: 128 * 1024 * 1024 }));
  const rune = metadata.packages.find((p) => p.name === "rune");
  const pin = rune?.source?.match(/^git\+(.+)\?rev=([0-9a-f]+)#([0-9a-f]+)$/);
  // Recheck print_el, CompactStyle equality and the Debug impls for Cold and its
  // paint fields before carrying the patch across a Rune update.
  if (pin?.[3] !== "4f71f794681774c7887a323f9800516368c8e451") {
    throw new Error("Review scripts/rune-region.patch for this Rune revision, or use cargo with --config scripts/dev-streaming.toml alone.");
  }

  const src = dirname(rune.manifest_path);
  const workspace = read(resolve(src, "../../Cargo.toml"));
  // Give the copied crate its own workspace. Resolve sibling paths back to their original
  // Git source so Cargo's paths override changes only `rune`, including in transitive users.
  const deps = workspace.slice(workspace.indexOf("[workspace.package]"), workspace.indexOf("[profile.dev]"))
    .replace(/^(\S+) = \{ path = "[^"]+"(.*)$/gm, (_, name, tail) => {
      if (!rune.dependencies.some((dep) => dep.name === name)) return "";
      return `${name} = { git = ${JSON.stringify(pin[1])}, rev = "${pin[2]}"${tail}`;
    });
  const manifest = [read(rune.manifest_path), '[workspace]\nresolver = "3"', deps,
    workspace.slice(workspace.indexOf("[workspace.lints.rust]"))].join("\n");
  const key = keyOf(manifest);
  const dest = `${root}/${key}`;
  if (!existsSync(dest)) publish(src, dest, manifest);
  if (!existsSync(join(dest, "src/lib.rs")) || read(join(dest, "Cargo.toml")) !== manifest) {
    throw new Error(`Incomplete or modified Rune copy in ${dest}; inspect it before rebuilding.`);
  }
  writeFileSync(index, `${inputs} ${key}`);
  return dest;
}

const dest = cached() ?? prepare();
const paths = `paths=[${JSON.stringify(resolve(dest).replaceAll("\\", "/"))}]`;
const result = spawnSync("cargo", [command, ...cargo, "--config", paths, "-p", "opencode-desktop",
  ...(timings ? ["--timings"] : args.length ? ["--", ...args] : [])], { stdio: "inherit" });
if (result.error) throw result.error;
process.exitCode = result.status ?? 1;
