import { existsSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { folderIcon } from "../src/folder-icons";
import { REMINDERS, RESULTS } from "../src/lib/finder";
import { TOOLS } from "../src/toolbar";

const css = readFileSync("src/retro.css", "utf8");

describe("retro theme", () => {
  it("has a pixel icon for every toolbar button", () => {
    for (const id of Object.keys(TOOLS)) expect(css, id).toContain(`[data-tool="${id}"]`);
  });
  it("has a pixel icon for every folder icon", () => {
    for (const label of ["INBOX", "SENT", "\\Outbox", "STARRED", "UNREAD", "ALL", "PARKED", "ATTACHMENTS", "DRAFT", "SPAM", "TRASH", "Faktury", REMINDERS, RESULTS]) {
      const name = /data-icon="([^"]+)"/.exec(folderIcon(label).value)?.[1];
      expect(css, label).toContain(`[data-icon="${name}"]`);
    }
  });
  it("points only to files that exist", () => {
    for (const [, file] of css.matchAll(/url\("\.\/([^"?]+)/g)) expect(existsSync(`src/${file}`), file).toBe(true);
  });
});
