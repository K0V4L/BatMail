import { REMINDERS, RESULTS, UNIFIED, savedId } from "./lib/finder";
import { SafeHtml } from "./lib/html";

/** Outline folder icons drawn with currentColor, so they take the theme's icon colour (emoji cannot). */
const SHAPES: Record<string, string> = {
  INBOX: '<path d="M3 13l3-8h12l3 8v6H3z"/><path d="M3 13h5l1.5 3h5L16 13h5"/>',
  SENT: '<path d="M21 3L10 14"/><path d="M21 3l-7 18-4-7-7-4z"/>',
  "\\Outbox": '<path d="M3 13l3-8h12l3 8v6H3z"/><path d="M12 17V9"/><path d="M8.5 12L12 8.5l3.5 3.5"/>',
  STARRED: '<path d="M12 3l2.8 5.7 6.2.9-4.5 4.4 1.1 6.2L12 17.3l-5.6 2.9 1.1-6.2L3 9.6l6.2-.9z"/>',
  UNREAD: '<path d="M3 5h18v14H3z"/><path d="M3 6l9 7 9-7"/>',
  ALL: '<path d="M4 4h16v5H4z"/><path d="M5 9v11h14V9"/><path d="M10 13h4"/>',
  PARKED: '<path d="M4 4h16v16H4z"/><path d="M10 17V8h3a2.5 2.5 0 0 1 0 5h-3"/>',
  ATTACHMENTS: '<path d="M20 11.5l-8.5 8.5a5 5 0 0 1-7-7L13 4.5a3.3 3.3 0 0 1 4.7 4.7L9.5 17.5a1.6 1.6 0 0 1-2.3-2.3L15 7.5"/>',
  DRAFT: '<path d="M4 20l1-4.5L16.5 4l3.5 3.5L8.5 19z"/><path d="M14 6.5l3.5 3.5"/>',
  SPAM: '<circle cx="12" cy="12" r="9"/><path d="M5.7 5.7l12.6 12.6"/>',
  TRASH: '<path d="M3 6h18"/><path d="M8 6V4h8v2"/><path d="M19 6l-1 14H6L5 6"/><path d="M10 11v6M14 11v6"/>',
};
const BELL = '<path d="M6 16V11a6 6 0 0 1 12 0v5l2 2H4z"/><path d="M10 21h4"/>';
const FINDER = '<circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5L21 21"/>';
const FOLDER = '<path d="M3 6h6l2 2.5h10V19H3z"/>';

export function folderIcon(label: string): SafeHtml {
  if (label === UNIFIED) return folderIcon("INBOX");
  // The name (data-icon) lets a theme draw the icon its own way (retro.css).
  const [name, shape] = label === REMINDERS ? ["bell", BELL] : label === RESULTS || savedId(label) !== null ? ["finder", FINDER]
    : Object.hasOwn(SHAPES, label) ? [label.replace("\\", "").toLowerCase(), SHAPES[label]] : ["folder", FOLDER];
  return new SafeHtml(`<svg class="folder-icon" data-icon="${name}" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${shape}</svg>`);
}
