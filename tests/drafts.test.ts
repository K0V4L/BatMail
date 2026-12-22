import { describe, expect, it, vi } from "vitest";
import { encodeAttachment } from "../src/lib/attachment-files";
import { decodeFile, DraftKeeper, draftMatches, newSession, parseDraft, withoutSignature, type DraftPayload } from "../src/lib/drafts";

const payload = (over: Partial<DraftPayload> = {}): DraftPayload => ({
  aliasId: "me", action: "compose", to: "anna@x.pl", cc: "", bcc: "", subject: "Oferta", body: "Dzień dobry", parent: null, security: null, files: 0, ...over,
});

function fakeStore() {
  const rows = new Map<number, unknown>();
  let seq = 0;
  return {
    rows,
    save: vi.fn(async (id: number | null, p: DraftPayload) => {
      await new Promise((r) => setTimeout(r, 5));
      const key = id ?? ++seq;
      rows.set(key, p);
      return key;
    }),
    remove: vi.fn(async (id: number) => { rows.delete(id); }),
  };
}

describe("DraftKeeper", () => {
  it("keeps one copy when saves overlap", async () => {
    const store = fakeStore();
    const keeper = new DraftKeeper(store, encodeAttachment);
    const s = newSession({ dirty: true });
    const results = await Promise.all([keeper.save(s, payload({ body: "a" }), []), keeper.save(s, payload({ body: "ab" }), [])]);
    expect(results).toEqual([true, false]);
    expect([...store.rows.values()]).toEqual([payload({ body: "ab" })]);
  });

  it("does not bring back a sent draft", async () => {
    const store = fakeStore();
    const keeper = new DraftKeeper(store, encodeAttachment);
    const s = newSession();
    const first = keeper.save(s, payload(), []);
    const late = keeper.save(s, payload(), []);
    await Promise.all([first, keeper.close(s), late]);
    await keeper.save(s, payload(), []);
    expect(store.rows.size).toBe(0);
  });

  it("writes attachments only when they changed, and again after a failure", async () => {
    const store = fakeStore();
    const keeper = new DraftKeeper(store, encodeAttachment);
    const s = newSession({ dirty: true, filesDirty: true });
    const file = new File(["zażółć"], "a.txt", { type: "text/plain" });
    store.save.mockRejectedValueOnce(new Error("disk"));
    await expect(keeper.save(s, payload(), [file])).rejects.toThrow("disk");
    expect(s).toMatchObject({ dirty: true, filesDirty: true });
    await keeper.save(s, payload(), [file]);
    await keeper.save(s, payload(), [file]);
    const files = store.save.mock.calls.map((c) => (c as unknown[])[2] as null | { filename: string }[]);
    expect(files[1]).toHaveLength(1);
    expect(files[2]).toBeNull();
  });
});

describe("draft helpers", () => {
  it("restores attachments byte for byte", async () => {
    const back = decodeFile(await encodeAttachment(new File([new Uint8Array([0, 255, 10])], "x.bin", { type: "image/png" })));
    expect([...new Uint8Array(await back.arrayBuffer())]).toEqual([0, 255, 10]);
    expect([back.name, back.type]).toEqual(["x.bin", "image/png"]);
  });
  it("survives a damaged row", () => {
    expect(parseDraft({ id: 1, payload_json: JSON.stringify({ priority: 1, receipt: true }), updated_ts: 5 }).payload).toMatchObject({ priority: 1, receipt: true });
    expect(parseDraft({ id: 1, payload_json: "{oops", updated_ts: 5 })).toMatchObject({ id: 1, payload: { subject: "", action: "compose" } });
  });
  it("searches every field for every word", () => {
    expect(draftMatches(payload(), "ofer ANNA")).toBe(true);
    expect(draftMatches(payload(), "oferta jan")).toBe(false);
    expect(draftMatches(payload(), "")).toBe(true);
  });
  it("drops the closing signature but not a quote below it", () => {
    expect(withoutSignature("Treść\n\n-- \nJan")).toBe("Treść");
    expect(withoutSignature("Treść\n-- \nJan\n> cytat")).toContain("> cytat");
    expect(withoutSignature("Bez stopki")).toBe("Bez stopki");
  });
});
