// The licenses of the libraries in the game, for those who get its WebAssembly:
//   node web/libraries.mjs OUT.txt [CARGO_ARGUMENT...]
// The texts are the files that the libraries bring along. If one brings none, OUT.txt says so.
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { pathToFileURL } from "node:url";

const LICENSE = /^(un)?licen[sc]e|^(copying|copyright|notice)([-_.]|$)|[-_]licen[sc]e(\.(txt|md))?$/i;
const CODE = /\.(rs|py|js|html|toml|json)$/i;
const NOT_BUILT = new Set(["tests", "examples", "benches", "target", ".git"]);

/** The paths of the license files in the folder of a library. */
export function licenseFiles(folder, below = "") {
  return readdirSync(join(folder, below), { withFileTypes: true })
    .sort((a, b) => (a.name < b.name ? -1 : 1))
    .flatMap((entry) => {
      const path = below + entry.name;
      if (entry.isDirectory()) {
        return NOT_BUILT.has(entry.name) ? [] : licenseFiles(folder, `${path}/`);
      }
      return LICENSE.test(entry.name) && !CODE.test(entry.name) ? [path] : [];
    });
}

/**
 * The packages of `cargo metadata` that `cargo tree` names. The former also lists optional ones
 * that are not built.
 */
export function librariesOf(metadata, tree) {
  const name = (one) => `${one.name} ${one.version}`;
  const built = new Set(tree.split(/\r?\n/).map((line) => line.split(" ").slice(0, 2).join(" ").replace(" v", " ")));
  return metadata.packages
    .filter((one) => built.has(name(one)) && one.source !== null)
    .sort((a, b) => (name(a) < name(b) ? -1 : 1));
}

/** The text about these packages. Equal texts are there once. */
export function describe(packages) {
  const texts = new Map();
  const without = [];
  const list = packages.map((one) => {
    const name = `${one.name} ${one.version}`;
    const folder = dirname(one.manifest_path);
    const files = new Set(licenseFiles(folder));
    if (one.license_file) files.add(one.license_file);
    if (files.size === 0) without.push(one);
    for (const file of files) {
      const text = readFileSync(join(folder, file), "utf8").replace(/\r\n?/g, "\n").trim();
      const key = text.replace(/\s+/g, " ");
      if (!texts.has(key)) texts.set(key, { text, from: [] });
      texts.get(key).from.push(file.includes("/") ? `${name} (${file})` : name);
    }
    return `${name}: ${one.license ?? `see ${one.license_file}`}\n`;
  });
  let out = `LIBRARIES

The ${packages.length} libraries with which the game was built, and the licenses that they name. The source of
each is at https://crates.io/crates/NAME/VERSION. The texts that they bring along follow the list.

${list.join("")}`;
  if (without.length > 0) {
    out += "\n\nThese bring no text of a license along:\n\n";
    for (const one of without) {
      const about = [one.license, one.authors.join(", ").replace(/ ?<[^>]*>/g, ""), one.repository].filter(Boolean);
      out += `${one.name} ${one.version}: ${about.join("; ")}\n`;
    }
  }
  for (const { text, from } of texts.values()) {
    out += `\n\n========== ${[...new Set(from)].join(", ")} ==========\n\n${text}\n`;
  }
  return out;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [out, ...more] = process.argv.slice(2);
  const cargo = (...command) =>
    execFileSync("cargo", [...command, "--locked", ...more], { encoding: "utf8", maxBuffer: 2 ** 28 });
  const target = "wasm32-unknown-unknown";
  const metadata = JSON.parse(cargo("metadata", "--format-version", "1", "--filter-platform", target));
  const tree = cargo("tree", "--target", target, "--edges", "normal", "--prefix", "none", "--format", "{p}");
  const packages = librariesOf(metadata, tree);
  const rust = execFileSync("rustc", ["--version"], { encoding: "utf8" }).trim();
  writeFileSync(out, `${describe(packages)}

========== The standard library of Rust ==========

Built with ${rust}. It is licensed under MIT OR Apache-2.0. The notices of its parts are in
share/doc/rust/COPYRIGHT-library.html of that version of Rust, https://www.rust-lang.org/.
`);
  console.log(`${basename(out)}: ${packages.length} libraries`);
}
