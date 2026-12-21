import { describe, expect, it } from "vitest";
import { addRecipients, applyGroup, contactLabel, emptyDetails, groupAddresses, initials, matchingGroups, parseExtraEmails } from "../src/lib/contacts";
import type { ContactGroup, SavedContact } from "../src/lib/types";

const contact = (id: number, name: string, email: string): SavedContact => ({ id, name, email, note: "", details: emptyDetails(), photo: "", groups: [] });
const book = [contact(1, "Anna", "anna@x.pl"), contact(2, "Bartek", "bartek@x.pl"), contact(3, "Celina", "celina@x.pl")];
const group = (hidden: boolean): ContactGroup => ({ id: 7, name: "Klub książki", note: "", hidden, members: [1, 2, 3] });

describe("contact groups in the recipient field", () => {
  it("finds groups by any word, ignoring accents, and skips empty ones", () => {
    const groups = [group(true), { ...group(true), id: 8, name: "Pusta", members: [] }];
    expect(matchingGroups(groups, "ksi").map((g) => g.id)).toEqual([7]);
    expect(matchingGroups(groups, "klub").map((g) => g.id)).toEqual([7]);
    expect(matchingGroups(groups, "pus")).toEqual([]);
    expect(matchingGroups(groups, "")).toEqual([]);
  });

  it("a hidden group goes to Bcc without the sender or people already in To", () => {
    const r = applyGroup({ to: "Bartek <bartek@x.pl>, klu", bcc: "" }, group(true), book, new Set(["celina@x.pl"]));
    expect(r.to).toBe("Bartek <bartek@x.pl>");
    expect(r.bcc).toBe("anna@x.pl");
  });

  it("an open group goes to To, each address once", () => {
    const r = applyGroup({ to: "anna@x.pl, klub", bcc: "z@y.pl" }, group(false), book, new Set());
    expect(r.to).toBe("anna@x.pl, bartek@x.pl, celina@x.pl");
    expect(r.bcc).toBe("z@y.pl");
  });

  it("lists member addresses in book order and merges recipient lists", () => {
    expect(groupAddresses({ ...group(true), members: [3, 1] }, book)).toEqual(["anna@x.pl", "celina@x.pl"]);
    expect(addRecipients("", ["a@x.pl", "A@x.pl", "b@x.pl"])).toBe("a@x.pl, b@x.pl");
  });
});

describe("contact helpers", () => {
  it("labels and initials", () => {
    const c = contact(1, "", "jan.kowalski@x.pl");
    expect(contactLabel(c)).toBe("jan.kowalski@x.pl");
    expect(initials(c)).toBe("JK");
    c.details.first_name = "Jan";
    expect(contactLabel(c)).toBe("Jan");
    expect(initials(contact(2, "Anna Maria Nowak", "a@x.pl"))).toBe("AN");
  });
  it("parses extra addresses", () => {
    expect(parseExtraEmails("a@x.pl\n b@x.pl, c@x.pl;\n\n")).toEqual(["a@x.pl", "b@x.pl", "c@x.pl"]);
  });
});
