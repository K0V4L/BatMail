// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { bodyRules, layOut } from "../src/lib/print-message";
import { listRows, threadsOf } from "../src/lib/threads";
import type { MessageRow } from "../src/lib/types";

const row = (id: number, gm_thrid: number, date_ts: number, seen = true) => ({ id, gm_thrid, date_ts, seen }) as MessageRow;
const rows = [row(1, 7, 10), row(4, 7, 40, false), row(5, 7, 50), row(3, 0, 30), row(2, 0, 20)];

describe("threads", () => {
  it("shows a closed thread as its first message with the newest date", () => {
    const list = listRows(rows, true, new Set());
    expect(list.map((r) => r.row.id)).toEqual([1, 3, 2]);
    expect(list[0]).toMatchObject({ replies: 2, open: false, hiddenUnread: 1, date: 50 });
    expect(list[1]).toMatchObject({ replies: 0, reply: false });
  });
  it("shows the replies of an open thread", () => {
    const list = listRows(rows, true, new Set([7]));
    expect(list.map((r) => [r.row.id, r.reply])).toEqual([[1, false], [4, true], [5, true], [3, false], [2, false]]);
    expect(list[0]).toMatchObject({ hiddenUnread: 0, date: 10 });
  });
  it("leaves the list alone when the view is off", () => {
    expect(listRows(rows, false, new Set([7])).map((r) => r.row.id)).toEqual([1, 4, 5, 3, 2]);
  });
  it("counts only threads with replies", () => {
    expect(threadsOf(rows)).toEqual([7]);
  });
});

describe("printing", () => {
  it("points page styles at the printed message", () => {
    expect(bodyRules("body{color:red} html, body.x > p{a:b} .body{c:d} tbody td{e:f}"))
      .toBe(".bm-body{color:red} .bm-body, .bm-body.x > p{a:b} .body{c:d} tbody td{e:f}");
  });
  it("lays out text without reading it as HTML, and HTML apart from the app", () => {
    const area = document.createElement("div");
    layOut(area, [
      { subject: "<b>A</b>", headers: [["From", "x <a@b.pl>"]], html: null, text: "<script>1</script>" },
      { subject: "B", headers: [], html: "<style>body{color:red}</style><body style='margin:0'><p>hi</p></body>", text: "" },
    ]);
    expect(area.querySelectorAll("article").length).toBe(2);
    expect(area.querySelector("h1")!.textContent).toBe("<b>A</b>");
    expect(area.querySelector("script, b, style")).toBeNull();
    const shadow = area.querySelectorAll("article")[1].lastElementChild!.shadowRoot!;
    expect(shadow.querySelector(".bm-body p")!.textContent).toBe("hi");
    expect(shadow.querySelector("style")!.textContent).toBe(".bm-body{color:red}");
  });
});
