import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { confirmed } from "../src/lib/confirm";

const answer = (f: () => unknown): void => { vi.stubGlobal("window", { confirm: f }); };

describe("yes/no questions", () => {
  afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });

  it("waits for the answer of the app's dialog, which comes as a promise", async () => {
    answer(async () => false);
    expect(await confirmed("?")).toBe(false);
    answer(async () => true);
    expect(await confirmed("?")).toBe(true);
  });

  it("works with the browser's own dialog", async () => {
    answer(() => false);
    expect(await confirmed("?")).toBe(false);
    answer(() => true);
    expect(await confirmed("?")).toBe(true);
  });

  it("takes a question that could not be shown as a no", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    answer(async () => { throw new Error("dialog.message not allowed"); });
    expect(await confirmed("?")).toBe(false);
  });

  it("is the only way the app asks, and every window may show the dialog", () => {
    const files = readdirSync("src", { recursive: true, encoding: "utf8" }).filter((f) => f.endsWith(".ts") && f !== join("lib", "confirm.ts"));
    expect(files.filter((f) => /window\.confirm\(/.test(readFileSync(join("src", f), "utf8")))).toEqual([]);
    for (const f of readdirSync("src-tauri/capabilities")) {
      expect(JSON.parse(readFileSync(join("src-tauri/capabilities", f), "utf8")).permissions).toContain("dialog:allow-message");
    }
  });
});
