import { describe, expect, it } from "vitest";
import { DEFAULT_NOTIFY, notificationText, parseNotify } from "../src/lib/notify";

const words = { count: (n: number) => `Nowe: ${n}`, noSubject: "(bez tematu)" };
const m = (from: string, subject: string) => ({ from, subject });

describe("new mail notification", () => {
  it("names the sender of a single message", () => {
    expect(notificationText({ count: 1, newest: [m("Anna", "")] }, "full", words)).toEqual({ title: "Anna", body: "(bez tematu)" });
  });
  it("sums up several messages", () => {
    expect(notificationText({ count: 5, newest: [m("Anna", "A"), m("Jan", "B")] }, "full", words)).toEqual({ title: "Nowe: 5", body: "Anna: A\nJan: B\n…" });
  });
  it("can hide who wrote and what about", () => {
    const text = notificationText({ count: 1, newest: [m("Anna", "Tajne")] }, "count", words)!;
    expect(JSON.stringify(text)).not.toMatch(/Anna|Tajne/);
  });
  it("stays silent when off or when nothing came", () => {
    expect(notificationText({ count: 1, newest: [m("Anna", "A")] }, "off", words)).toBeNull();
    expect(notificationText({ count: 0, newest: [] }, "full", words)).toBeNull();
  });
  it("reads damaged settings as the defaults", () => {
    expect(parseNotify("{")).toEqual(DEFAULT_NOTIFY);
    expect(parseNotify(null)).toEqual(DEFAULT_NOTIFY);
    expect(parseNotify('{"mode":"x","sound":false}')).toEqual({ mode: "full", sound: false, badge: true });
  });
});
