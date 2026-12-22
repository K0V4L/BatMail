import { describe, expect, it } from "vitest";
import { renamedLabel, renameInConfig } from "../src/lib/folders";
import { mockBackend } from "../src/lib/mock-db";

describe("folders", () => {
  it("renames a folder with its subfolders only", () => {
    const r = (l: string) => renamedLabel(l, "Klienci", "Firmy", "/");
    expect(["Klienci", "Klienci/Faktury", "Klienci2", "INBOX"].map(r)).toEqual(["Firmy", "Firmy/Faktury", "Klienci2", "INBOX"]);
    const config = {
      filters: [{ id: "a", conditions: [], actions: [{ type: "move_to", label: "Klienci/Faktury" }, { type: "star" }] }],
      folder_templates: { Klienci: { reply: "x" } },
    };
    renameInConfig(config, r);
    expect(config.filters[0].actions[0]).toEqual({ type: "move_to", label: "Firmy/Faktury" });
    expect(config.folder_templates).toEqual({ Firmy: { reply: "x" } });
  });

  it("moves a message out of the inbox and keeps it in All messages", async () => {
    const [m] = await mockBackend.listMessages("INBOX");
    await mockBackend.createFolder("Nowy");
    expect((await mockBackend.listLabels()).find((l) => l.label === "Nowy")?.total).toBe(0);
    expect(await mockBackend.moveMessages([m.id], "INBOX", "Nowy")).toBe(1);
    expect((await mockBackend.listMessages("INBOX")).some((x) => x.id === m.id)).toBe(false);
    expect((await mockBackend.listMessages("Nowy")).map((x) => x.id)).toEqual([m.id]);
    expect((await mockBackend.listMessages("ALL")).some((x) => x.id === m.id)).toBe(true);
  });
});
