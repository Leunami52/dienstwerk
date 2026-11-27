// Licence texts of the JavaScript/CSS libraries that end up in the app window – found by building it and
// listing the npm packages of the bundled modules (npm's dependency kinds don't tell: Svelte is compiled in).
// Printed to stdout; scripts/package.sh puts it next to the Rust list of `cargo about`.
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "vite";

const app = new URL("..", import.meta.url).pathname;
const packages = new Set();
const outDir = mkdtempSync(join(tmpdir(), "dienstwerk-licenses-"));
await build({
  root: app,
  logLevel: "silent",
  build: { outDir, emptyOutDir: true },
  plugins: [{
    name: "collect-packages",
    generateBundle(_, bundle) {
      for (const chunk of Object.values(bundle)) {
        for (const id of chunk.moduleIds ?? []) {
          const m = id.match(/node_modules\/((?:@[^/]+\/)?[^/]+)\//);
          if (m) packages.add(m[1]);
        }
      }
    },
  }],
});
rmSync(outDir, { recursive: true, force: true });

// the Tauri JS libraries carry no licence text: they come from the same project as the Rust crates
const crateDirs = Object.fromEntries(
  JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1"], { cwd: app, encoding: "utf8", maxBuffer: 1 << 28 }))
    .packages.map((p) => [p.name, p.manifest_path.replace(/\/Cargo\.toml$/, "")]),
);
const tauriCrate = (name) => (name === "@tauri-apps/api" ? "tauri" : name.replace("@tauri-apps/", "tauri-"));

const licenceFiles = (dir) =>
  readdirSync(dir).filter((f) => /^(licen[cs]e|copying)([-_.].*)?$/i.test(f) && !f.endsWith(".spdx")).sort();

const parts = ["Libraries in the app window (JavaScript/CSS)", "============================================", ""];
for (const name of [...packages].sort()) {
  const dir = join(app, "node_modules", name);
  const pkg = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  let from = dir;
  let files = licenceFiles(dir);
  if (!files.length && name.startsWith("@tauri-apps/") && crateDirs[tauriCrate(name)]) {
    from = crateDirs[tauriCrate(name)];
    files = licenceFiles(from);
  }
  if (!files.length) throw new Error(`${name}: no licence text found`);
  parts.push("-".repeat(80), `${name} ${pkg.version} – ${pkg.license}`, "");
  for (const f of files) parts.push(readFileSync(join(from, f), "utf8").trim(), "");
}
// copied into the sources (src/styles/pico.min.css), not from node_modules
const pico = readFileSync(join(app, "src/styles/pico.min.css"), "utf8").match(/\/\*!([\s\S]*?)\*\//)?.[1] ?? "";
if (!existsSync(join(app, "src/styles/pico.min.css")) || !pico.includes("MIT")) throw new Error("pico.min.css: licence header missing");
parts.push("-".repeat(80), "Pico CSS (src/styles/pico.min.css) – MIT", "", pico.replace(/^\s*\* ?/gm, "").trim(), "",
  `MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the Software without restriction, including without limitation the
rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit
persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`, "");
process.stdout.write(parts.join("\n") + "\n");
