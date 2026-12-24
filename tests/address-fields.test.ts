import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { NO_AUTOCORRECT } from "../src/lib/html";

const page = readFileSync("index.html", "utf8");

describe("address fields", () => {
  it.each(["comp-to", "comp-cc", "comp-bcc", "contact-email", "contact-emails", "ma-email", "ma-username", "ma-imap-host", "ma-smtp-host"])(
    "%s is never capitalized or corrected by macOS", (id) => {
      const tag = new RegExp(`<(?:input|textarea) id="${id}"[^>]*>`).exec(page)?.[0];
      expect(tag).toContain(NO_AUTOCORRECT.value);
    });
});
