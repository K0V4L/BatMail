import { expect, it } from "vitest";
import { mockBackend } from "../src/lib/mock-db";

it("sorts, filters and limits the list before returning it", async () => {
  const list = (view: Parameters<typeof mockBackend.listMessages>[2]) => mockBackend.listMessages("INBOX", "", view);
  const all = await list({ sort: "date", desc: true, only: "all", limit: 100 });
  expect((await list({ sort: "date", desc: true, only: "all", limit: 2 })).map((r) => r.id)).toEqual(all.slice(0, 2).map((r) => r.id));
  expect((await list({ sort: "date", desc: false, only: "all", limit: 1 }))[0].id).toBe(all.at(-1)!.id);
  expect((await list({ sort: "date", desc: true, only: "unread", limit: 100 })).every((r) => !r.seen)).toBe(true);
  const subjects = (await list({ sort: "subject", desc: false, only: "all", limit: 100 })).map((r) => r.subject.toLowerCase());
  expect(subjects).toEqual([...subjects].sort());
});

it("keeps unsent messages in the outbox until they are removed", async () => {
  const [first, ...rest] = await mockBackend.outbox();
  await mockBackend.deleteQueued(first.id);
  expect(await mockBackend.outbox()).toEqual(rest);
});

it("shows the source of a message", async () => {
  const [row] = await mockBackend.listMessages("INBOX", "", { sort: "date", desc: true, only: "all", limit: 1 });
  const source = await mockBackend.messageSource(row.id);
  expect(source.text).toMatch(/^From: /m);
  expect(source.original).toBe(false);
});
