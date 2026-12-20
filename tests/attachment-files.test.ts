import { describe, expect, it } from "vitest";
import { encodeAttachment, MAX_ATTACHMENT_BYTES, withinAttachmentLimit } from "../src/lib/attachment-files";

describe("attachments", () => {
  it("allows exactly 15 MiB across files, but rejects a byte more", () => {
    expect(withinAttachmentLimit([{ size: MAX_ATTACHMENT_BYTES - 1 }, { size: 1 }])).toBe(true);
    expect(withinAttachmentLimit([{ size: MAX_ATTACHMENT_BYTES - 1 }, { size: 2 }])).toBe(false);
    expect(withinAttachmentLimit(Array.from({ length: 1025 }, () => ({ size: 0 })))).toBe(false);
  });

  it("preserves binary bytes when preparing a file", async () => {
    const file = new File([new Uint8Array([0, 1, 2, 255])], "report.bin");
    expect(await encodeAttachment(file)).toEqual({
      filename: "report.bin", content_type: "application/octet-stream", content_base64: "AAEC/w==",
    });
  });
});
