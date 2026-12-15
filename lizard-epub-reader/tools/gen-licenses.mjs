#!/usr/bin/env node
// Generates src/assets/third-party-licenses.txt: the open-source notices for everything Lizard
// ships (npm runtime packages incl. bundled fonts, and the Rust crates compiled into the app).
// Run from lizard-epub-reader/:  node tools/gen-licenses.mjs
// Re-run whenever dependencies change.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const out = join(root, "src/assets/third-party-licenses.txt");
const LICENSE_FILE = /^(licen[cs]e|copying|ofl)([-._].*)?(\.(md|txt))?$/i;

function licenseFiles(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir).filter((f) => LICENSE_FILE.test(f)).sort();
}

const parts = [];
parts.push(
  "Lizard: third-party software notices",
  "=====================================",
  "",
  "Lizard is built with the open-source software listed below. Each component is used under",
  "the licence shown. Full licence texts follow each section.",
  ""
);

// ---- Artwork (not covered by the GPL) ----
parts.push(
  "Artwork",
  "-------",
  "",
  "== \"Cherry Monstera\" leaf (app icon and in-app leaf)",
  "Illustration by Icons 8 Ouch! https://icons8.com/illustrations/author/zD2oqC8lLBBA",
  "Source: https://icons8.com/illustrations/illustration/cherry-monstera-3",
  "Used under the Icons8 licence (https://icons8.com/license). Not covered by Lizard's GPL-3.0.",
  ""
);

// ---- Dictionary data ----
parts.push(
  "Dictionary data",
  "---------------",
  "",
  "== Webster's Revised Unabridged Dictionary (1913)",
  "Public domain. Definitions in the offline dictionary.",
  "",
  "== Open English WordNet 2025 edition",
  "https://github.com/globalwordnet/english-wordnet",
  "Modern definitions, examples and synonyms. Licensed under the Creative Commons",
  "Attribution 4.0 International licence (CC BY 4.0): https://creativecommons.org/licenses/by/4.0/",
  "Changes made by Lizard: converted to SQLite; each sense keeps its definition and first",
  "example only; synonyms are limited to eight per word. Open English WordNet is derived",
  "from Princeton WordNet 3.0 (licence below).",
  "",
  "== Optional dictionary pack: English Wiktionary (not bundled)",
  "Users can add a pack built from Wiktionary (via Wiktextract, https://kaikki.org) in",
  "Settings → Dictionary. Its content is by Wiktionary contributors under CC BY-SA 4.0",
  "(https://creativecommons.org/licenses/by-sa/4.0/) and the GFDL; the pack carries this notice.",
  "The pack builder (src-tauri/tools/build-dictionary/src/wiktionary.rs) is part of Lizard's source.",
  "",
  "== AGID (Automatically Generated Inflection Database) 2016.01.19",
  "http://wordlist.aspell.net. Used for word forms (\"ran\" -> \"run\").",
  "",
  "  Copyright 2000-2014 by Kevin Atkinson",
  "",
  "  Permission to use, copy, modify, distribute and sell this database,",
  "  the associated scripts, the output created form the scripts and its",
  "  documentation for any purpose is hereby granted without fee,",
  "  provided that the above copyright notice appears in all copies and",
  "  that both that copyright notice and this permission notice appear in",
  "  supporting documentation. Kevin Atkinson makes no representations",
  "  about the suitability of this array for any purpose. It is provided",
  "  \"as is\" without express or implied warranty.",
  "",
  "  AGID's part-of-speech data is derived from Alan Beale's 2of12id (from the",
  "  public-domain Moby part-of-speech list) and WordNet (licence below).",
  "",
  "== WordNet 3.1 (exception lists: irregular word forms)",
  "https://wordnet.princeton.edu",
  "",
  "  This software and database is being provided to you, the LICENSEE, by",
  "  Princeton University under the following license.  By obtaining, using",
  "  and/or copying this software and database, you agree that you have",
  "  read, understood, and will comply with these terms and conditions.:",
  "",
  "  Permission to use, copy, modify and distribute this software and",
  "  database and its documentation for any purpose and without fee or",
  "  royalty is hereby granted, provided that you agree to comply with",
  "  the following copyright notice and statements, including the disclaimer,",
  "  and that the same appear on ALL copies of the software, database and",
  "  documentation, including modifications that you make for internal",
  "  use or for distribution.",
  "",
  "  WordNet 3.1 Copyright 2011 by Princeton University.  All rights reserved.",
  "",
  "  THIS SOFTWARE AND DATABASE IS PROVIDED \"AS IS\" AND PRINCETON",
  "  UNIVERSITY MAKES NO REPRESENTATIONS OR WARRANTIES, EXPRESS OR",
  "  IMPLIED.  BY WAY OF EXAMPLE, BUT NOT LIMITATION, PRINCETON",
  "  UNIVERSITY MAKES NO REPRESENTATIONS OR WARRANTIES OF MERCHANT-",
  "  ABILITY OR FITNESS FOR ANY PARTICULAR PURPOSE OR THAT THE USE",
  "  OF THE LICENSED SOFTWARE, DATABASE OR DOCUMENTATION WILL NOT",
  "  INFRINGE ANY THIRD PARTY PATENTS, COPYRIGHTS, TRADEMARKS OR",
  "  OTHER RIGHTS.",
  "",
  "  The name of Princeton University or Princeton may not be used in",
  "  advertising or publicity pertaining to distribution of the software",
  "  and/or database.  Title to copyright in this software, database and",
  "  any associated documentation shall at all times remain with",
  "  Princeton University and LICENSEE agrees to preserve same.",
  ""
);

// ---- npm runtime dependencies (bundled into the app) ----
const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
parts.push("JavaScript packages and fonts", "-----------------------------", "");
for (const name of Object.keys(pkg.dependencies || {}).sort()) {
  const dir = join(root, "node_modules", name);
  const meta = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  parts.push(`== ${name} ${meta.version} (${meta.license || "see licence text"})`);
  if (meta.homepage) parts.push(meta.homepage);
  for (const f of licenseFiles(dir)) parts.push("", readFileSync(join(dir, f), "utf8").trim());
  // pdf.js bundles WebAssembly decoders (JBIG2, OpenJPEG, QCMS, QuickJS) with their own licences
  const wasmDir = join(dir, "wasm");
  if (existsSync(wasmDir)) {
    for (const f of readdirSync(wasmDir).filter((n) => n.startsWith("LICENSE")).sort()) {
      parts.push("", `-- ${name}/wasm/${f}`, readFileSync(join(wasmDir, f), "utf8").trim());
    }
  }
  parts.push("");
}

// ---- Rust crates compiled into the app (normal dependencies, all targets) ----
const meta = JSON.parse(
  execFileSync("cargo", ["metadata", "--format-version", "1", "--manifest-path", join(root, "src-tauri/Cargo.toml")], {
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
  })
);
const byId = new Map(meta.packages.map((p) => [p.id, p]));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const rootId = meta.resolve.root;
const seen = new Set();
const stack = [rootId];
while (stack.length) {
  const id = stack.pop();
  if (seen.has(id)) continue;
  seen.add(id);
  for (const d of nodes.get(id)?.deps || []) {
    if (d.dep_kinds.some((k) => k.kind === null)) stack.push(d.pkg); // normal deps only
  }
}
seen.delete(rootId);
const crates = [...seen].map((id) => byId.get(id)).sort((a, b) => a.name.localeCompare(b.name));

parts.push("", "Rust crates", "-----------", "");
const texts = new Map(); // licence file name pattern -> text (first copy found)
for (const c of crates) {
  const authors = (c.authors || []).join(", ");
  parts.push(`${c.name} ${c.version}: ${c.license || c.license_file || "see crate"}${authors ? ` (${authors})` : ""}`);
  const dir = c.manifest_path.replace(/Cargo\.toml$/, "");
  for (const f of licenseFiles(dir)) {
    const key = f.toUpperCase().includes("APACHE") ? "Apache-2.0" : f.toUpperCase().includes("MIT") ? "MIT" : null;
    if (key && !texts.has(key)) texts.set(key, readFileSync(join(dir, f), "utf8").trim());
  }
}
for (const [key, text] of texts) {
  parts.push("", `== ${key} licence text (applies to crates listed under ${key} above)`, "", text);
}

writeFileSync(out, parts.join("\n") + "\n");
console.log(`Wrote ${out}: ${Object.keys(pkg.dependencies || {}).length} npm packages, ${crates.length} Rust crates`);
