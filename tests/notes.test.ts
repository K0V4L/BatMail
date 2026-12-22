// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { matching, noteTitle, openNotes, type Note } from "../src/notes";
import { IdleClock } from "../src/lib/auto-lock";

const settle = () => new Promise((r) => setTimeout(r));
const q = <T extends HTMLElement>(id: string) => document.querySelector<T>(`#${id}`)!;
function write(text: string): void {
  q<HTMLTextAreaElement>("notes-text").value = text;
  q("notes-text").dispatchEvent(new Event("input"));
}
afterEach(async () => { document.querySelector<HTMLElement>("#notes-close")?.click(); await settle(); });

describe("SmartBat", () => {
  it("names and finds notes", () => {
    expect(noteTitle("\n  Zakupy \n- chleb")).toBe("Zakupy");
    const notes = [{ id: 1, body: "Zakupy: chleb", updated_ts: 0 }, { id: 2, body: "Oferta", updated_ts: 0 }];
    expect(matching(notes, "CHLEB zakupy").map((n) => n.id)).toEqual([1]);
  });

  it("adds a new note once and saves the last text on closing", async () => {
    const save = vi.fn(async (id: number | null) => { await settle(); return id ?? 7; });
    await openNotes({ list: async () => [], save, remove: async () => undefined }, () => undefined);
    write("Pierwsza");
    q("notes-new").click();
    q("notes-list").querySelectorAll<HTMLElement>("[data-note]")[1].click();
    write("Pierwsza, poprawiona");
    q("notes-close").click();
    for (let i = 0; i < 5; i++) await settle();
    expect(save.mock.calls).toEqual([[null, "Pierwsza"], [7, "Pierwsza, poprawiona"]]);
    expect(document.querySelector("#notes")).toBeNull();
  });

  it("keeps the notepad open when the text could not be saved", async () => {
    window.confirm = vi.fn(() => false);
    await openNotes({ list: async (): Promise<Note[]> => [], save: async () => { throw new Error("dysk pełny"); }, remove: async () => undefined }, () => undefined);
    write("Ważne");
    q("notes-close").click();
    await settle();
    expect(document.querySelector("#notes")).not.toBeNull();
    expect(q("notes-status").textContent).toContain("dysk pełny");
    window.confirm = () => true;
  });
});

it("locks only after the chosen time without use", () => {
  let now = 0;
  const clock = new IdleClock(() => now);
  now = 5 * 60_000;
  expect(clock.expired(0)).toBe(false);
  expect(clock.expired(5)).toBe(true);
  clock.touch();
  expect(clock.expired(5)).toBe(false);
});
