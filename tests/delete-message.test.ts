import { describe, expect, it, vi } from "vitest";
import { deleteLocalMessage } from "../src/lib/delete-message";

describe("local message deletion", () => {
  it("deletes selected inbox and sent messages only after confirmation", async () => {
    vi.resetModules();
    const { mockBackend } = await import("../src/lib/mock-db");
    for (const folder of ["INBOX", "SENT"]) {
      const id = (await mockBackend.listMessages(folder))[0].id;
      const remove = vi.fn(mockBackend.deleteLocalMessage);
      expect(await deleteLocalMessage(id, () => false, remove)).toBe(false);
      expect(remove).not.toHaveBeenCalled();
      expect(await mockBackend.getMessage(id)).not.toBeNull();
      expect(await deleteLocalMessage(id, () => true, remove)).toBe(true);
      expect(await mockBackend.getMessage(id)).toBeNull();
      expect((await mockBackend.listMessages(folder)).some((message) => message.id === id)).toBe(false);
    }
  });

  it("propagates failure and allows retry", async () => {
    const remove = vi.fn().mockRejectedValueOnce(new Error("database unavailable")).mockResolvedValueOnce(undefined);
    await expect(deleteLocalMessage(7, () => true, remove)).rejects.toThrow("database unavailable");
    await expect(deleteLocalMessage(7, () => true, remove)).resolves.toBe(true);
    expect(remove).toHaveBeenCalledTimes(2);
  });
});

describe("deleting from the server", () => {
  it("is refused in the browser preview, which has no server, and keeps the message", async () => {
    vi.resetModules();
    const { mockBackend } = await import("../src/lib/mock-db");
    const id = (await mockBackend.listMessages("INBOX"))[0].id;
    await expect(deleteLocalMessage(id, () => true, (x) => mockBackend.deleteMessageOnServer(x).then(() => undefined))).rejects.toThrow();
    expect(await mockBackend.getMessage(id)).not.toBeNull();
  });
});
