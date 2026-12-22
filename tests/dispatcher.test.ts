// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { allowed, lostBy, openDispatcher, ordersOf, type Dispatched, type Order, type RemoteMessage } from "../src/dispatcher";

const mail = (uidl: string, here: RemoteMessage["here"] = "new"): RemoteMessage =>
  ({ uidl, here, size: 2048, from_name: "", from_email: `${uidl}@x.pl`, subject: `Temat <b>${uidl}</b>`, date_ts: 1766400000 });
const settle = () => new Promise((r) => setTimeout(r));
const done: Dispatched = { downloaded: 1, deleted: 1, skipped: 0, missing: 0, unreadable: 0 };

afterEach(() => {
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  vi.unstubAllGlobals();
});

describe("POP3 dispatcher", () => {
  it("turns the boxes into orders", () => {
    const none = { get: false, del: false, skip: false };
    expect(ordersOf(new Map([
      ["a", { ...none, get: true, del: true }], ["b", { ...none, del: true }], ["c", { ...none, skip: true }], ["d", none],
    ]))).toEqual([{ uidl: "a", wish: "download_delete" }, { uidl: "b", wish: "delete" }, { uidl: "c", wish: "skip" }]);
    expect(allowed(mail("a", "downloaded"))).toEqual({ get: false, del: true, skip: false });
    const list = [mail("a"), mail("b", "downloaded"), mail("c", "skipped")];
    const orders: Order[] = list.map((m) => ({ uidl: m.uidl, wish: "delete" }));
    expect(lostBy(orders, list).map((m) => m.uidl)).toEqual(["a", "c"]);
  });

  it("deletes only after a confirmation and shows no HTML from a subject", async () => {
    const dispatch = vi.fn(async (_email: string, _orders: Order[]) => done);
    const confirm = vi.fn(() => false);
    vi.stubGlobal("confirm", confirm);
    window.confirm = confirm;
    openDispatcher("jan@wp.pl", { list: async () => [mail("a"), mail("b", "downloaded")], peek: async () => "treść", dispatch }, async () => undefined);
    await settle();
    expect(document.querySelectorAll("#pd-rows tr")).toHaveLength(2);
    expect(document.querySelector("#pd-rows b")).toBeNull();
    const run = document.querySelector<HTMLButtonElement>("#pd-run")!;
    expect(run.disabled).toBe(true);
    document.querySelector<HTMLInputElement>('[data-mark="del"][data-uidl="a"]')!.click();
    run.click();
    await settle();
    expect(confirm).toHaveBeenCalledOnce();
    expect(dispatch).not.toHaveBeenCalled();
    confirm.mockReturnValue(true);
    run.click();
    await settle();
    expect(dispatch).toHaveBeenCalledWith("jan@wp.pl", [{ uidl: "a", wish: "delete" }]);
  });

  it("skipping excludes downloading and deleting", async () => {
    openDispatcher("jan@wp.pl", { list: async () => [mail("a")], peek: async () => null, dispatch: async () => done }, async () => undefined);
    await settle();
    const box = (c: string) => document.querySelector<HTMLInputElement>(`[data-mark="${c}"]`)!;
    box("get").click();
    box("skip").click();
    expect([box("get").checked, box("skip").checked]).toEqual([false, true]);
    box("del").click();
    expect([box("del").checked, box("skip").checked]).toEqual([true, false]);
  });
});
