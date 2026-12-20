// Sets the app version everywhere it is stored: node scripts/bump-version.mjs 0.2.0
import { readFileSync, writeFileSync } from "node:fs";

const version = process.argv[2];
if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) {
  console.error("Użycie: node scripts/bump-version.mjs 0.2.0");
  process.exit(1);
}
const edit = (path, fn) => writeFileSync(path, fn(readFileSync(path, "utf8")));
const json = (path) => edit(path, (s) => JSON.stringify({ ...JSON.parse(s), version }, null, 2) + "\n");

json("package.json");
json("src-tauri/tauri.conf.json");
edit("Cargo.toml", (s) => s.replace(/(\[workspace\.package\][^[]*?version = )"[^"]*"/, `$1"${version}"`));
console.log(`Wersja ${version}. Dalej: cargo check, commit, git tag v${version} && git push origin v${version}`);
