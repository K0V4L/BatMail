// Sets the app version everywhere it is stored.
//   node scripts/bump-version.mjs 0.2.0     exact version
//   node scripts/bump-version.mjs --pr 44   version from a pull request number: 0.44.0
// The "Version from PR" workflow runs it with --pr after every merge to main.
import { readFileSync, writeFileSync } from "node:fs";

const args = process.argv.slice(2);
let version = args[0];
if (args[0] === "--pr") {
  if (!/^\d+$/.test(args[1] ?? "")) {
    console.error("Użycie: node scripts/bump-version.mjs --pr 44");
    process.exit(1);
  }
  version = `0.${Number(args[1])}.0`;
}
if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) {
  console.error("Użycie: node scripts/bump-version.mjs 0.2.0  albo  --pr 44");
  process.exit(1);
}
const edit = (path, fn) => writeFileSync(path, fn(readFileSync(path, "utf8")));
const json = (path, fn) => edit(path, (s) => JSON.stringify(fn(JSON.parse(s)), null, 2) + "\n");

json("package.json", (o) => ({ ...o, version }));
json("src-tauri/tauri.conf.json", (o) => ({ ...o, version }));
json("package-lock.json", (o) => {
  o.version = version;
  if (o.packages?.[""]) o.packages[""].version = version;
  return o;
});
edit("Cargo.toml", (s) => s.replace(/(\[workspace\.package\][^[]*?version = )"[^"]*"/, `$1"${version}"`));
// Our own crates in Cargo.lock, so a build does not leave the lock file changed.
edit("Cargo.lock", (s) =>
  s.replace(/(\[\[package\]\]\nname = "batmail(?:-[a-z]+)?"\nversion = )"[^"]*"/g, `$1"${version}"`),
);
console.log(version);
