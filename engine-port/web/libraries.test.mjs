import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { describe, librariesOf, licenseFiles } from "./libraries.mjs";

/** A folder with these files for the time of `use`. */
function withFiles(files, use) {
  const folder = mkdtempSync(join(tmpdir(), "asciicker-libraries-"));
  try {
    for (const [name, text] of Object.entries(files)) {
      mkdirSync(dirname(join(folder, name)), { recursive: true });
      writeFileSync(join(folder, name), text);
    }
    return use(folder);
  } finally {
    rmSync(folder, { recursive: true });
  }
}

test("license files are found, also those of fonts and tables, but not those of tests", () => {
  const files = [
    "COPYING", "LICENSE-MIT", "UNLICENSE", "fonts/Fira-LICENSE", "src/license.rs", "src/notices.rs",
    "src/tables/LICENSE-UNICODE", "tests/LICENSE", "README.md",
  ];
  withFiles(Object.fromEntries(files.map((name) => [name, "text"])), (folder) => {
    assert.deepEqual(licenseFiles(folder), [
      "COPYING", "LICENSE-MIT", "UNLICENSE", "fonts/Fira-LICENSE", "src/tables/LICENSE-UNICODE",
    ]);
  });
});

test("only what is built counts, in the version that is built", () => {
  const one = (name, version, source = "registry") => ({ name, version, source });
  const packages = [one("game", "0.1.0", null), one("zip", "1.0.0"), one("zip", "2.0.0"), one("a", "1.0.0"), one("other", "1.0.0")];
  const tree = "game v0.1.0 (C:\\game)\nzip v2.0.0\r\na v1.0.0 (proc-macro)\nzip v2.0.0 (*)\n";
  assert.deepEqual(librariesOf({ packages }, tree), [packages[3], packages[2]]);
  assert.throws(() => librariesOf({ packages }, "zip v3.0.0\n"), /zip 3\.0\.0/);
});

test("equal texts are there once, and what is missing is said", () => {
  const files = { "a/LICENSE": "Copyright Ann\r\nterms\r\n", "b/LICENSE": "Copyright Ann\nterms", "c/README": "" };
  withFiles(files, (folder) => {
    const text = describe(["a", "b", "c"].map((name) => ({
      name, version: "1.0.0", license: "MIT", license_file: null, authors: ["Cid <cid@example.org>"], repository: null,
      manifest_path: join(folder, name, "Cargo.toml"),
    })));
    assert.equal(text.split("Copyright Ann").length, 2);
    assert.match(text, /=== a 1\.0\.0, b 1\.0\.0 ===/);
    assert.match(text, /no text of a license along:\n\nc 1\.0\.0: MIT; Cid\n/);
  });
});
