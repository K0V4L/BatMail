/**
 * Widths of the three panes of the mail view: folder tree | message list | preview. The first
 * two have a width of their own and the preview takes the rest; the borders between them can be
 * dragged (or moved with the arrow keys), and a double click brings back the default width.
 */
export interface PaneWidths { tree: number; list: number }
export type Pane = keyof PaneWidths;

export const DEFAULT_WIDTHS: PaneWidths = { tree: 288, list: 352 };
export const MIN_WIDTHS: PaneWidths = { tree: 180, list: 260 };
export const MIN_READER = 320;
const KEY = "batmail.panes";
const STEP = 16;

/** Reads stored widths; anything missing or senseless becomes the default. */
export function parseWidths(raw: string | null | undefined): PaneWidths {
  let saved: Partial<Record<Pane, unknown>> | null = null;
  try { saved = JSON.parse(raw ?? "null"); } catch { /* damaged value */ }
  const read = (pane: Pane): number => {
    const v = saved?.[pane];
    return typeof v === "number" && Number.isFinite(v) ? Math.max(MIN_WIDTHS[pane], Math.round(v)) : DEFAULT_WIDTHS[pane];
  };
  return { tree: read("tree"), list: read("list") };
}

/**
 * What fits in a window of the given width: the preview keeps its minimum, so the list gives way
 * first, then the tree. In a window too small for all three minimums the preview gets the rest.
 */
export function fitWidths(wanted: PaneWidths, total: number): PaneWidths {
  const room = total - MIN_READER;
  const list = Math.max(MIN_WIDTHS.list, Math.min(wanted.list, room - wanted.tree));
  const tree = Math.max(MIN_WIDTHS.tree, Math.min(wanted.tree, room - list));
  return { tree, list };
}

/** Moves one border: only that pane and the preview change, within the minimums. */
export function resizePane(shown: PaneWidths, pane: Pane, width: number, total: number): PaneWidths {
  const other = pane === "tree" ? shown.list : shown.tree;
  const max = Math.max(MIN_WIDTHS[pane], total - MIN_READER - other);
  return { ...shown, [pane]: Math.round(Math.min(Math.max(width, MIN_WIDTHS[pane]), max)) };
}

/** Connects the borders in `#view-mail`. `onResize` runs after the preview changed its width. */
export function initPanes(view: HTMLElement, onResize: () => void): void {
  const panes: Record<Pane, HTMLElement> = {
    tree: view.querySelector<HTMLElement>("#pane-tree")!,
    list: view.querySelector<HTMLElement>("#pane-list")!,
  };
  const splitters = [...view.querySelectorAll<HTMLElement>("[data-split]")];
  let wanted = parseWidths((() => { try { return localStorage.getItem(KEY); } catch { return null; } })());
  let shown = wanted;

  const show = (widths: PaneWidths): void => {
    shown = widths;
    for (const pane of ["tree", "list"] as const) panes[pane].style.width = `${widths[pane]}px`;
    for (const s of splitters) {
      const pane = s.dataset.split as Pane;
      s.setAttribute("aria-valuemin", String(MIN_WIDTHS[pane]));
      s.setAttribute("aria-valuemax", String(resizePane(widths, pane, Infinity, view.clientWidth)[pane]));
      s.setAttribute("aria-valuenow", String(widths[pane]));
    }
    onResize();
  };
  const move = (pane: Pane, width: number): void => show(resizePane(shown, pane, width, view.clientWidth));
  // Only a border the user moved is remembered; a narrow window alone doesn't change the choice.
  const save = (pane: Pane): void => {
    wanted = { ...wanted, [pane]: shown[pane] };
    try { localStorage.setItem(KEY, JSON.stringify(wanted)); } catch { /* storage unavailable */ }
  };

  for (const s of splitters) {
    const pane = s.dataset.split as Pane;
    let drag: { x: number; width: number } | null = null;
    s.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      s.setPointerCapture(e.pointerId);
      drag = { x: e.clientX, width: shown[pane] };
      document.documentElement.classList.add("resizing-panes");
    });
    s.addEventListener("pointermove", (e) => { if (drag) move(pane, drag.width + e.clientX - drag.x); });
    s.addEventListener("lostpointercapture", () => {
      document.documentElement.classList.remove("resizing-panes");
      if (drag && shown[pane] !== drag.width) save(pane);
      drag = null;
    });
    s.addEventListener("dblclick", () => { move(pane, DEFAULT_WIDTHS[pane]); save(pane); });
    s.addEventListener("keydown", (e) => {
      const dir = e.key === "ArrowLeft" ? -1 : e.key === "ArrowRight" ? 1 : 0;
      if (!dir || e.metaKey || e.ctrlKey || e.altKey) return;
      e.preventDefault();
      e.stopPropagation();
      move(pane, shown[pane] + dir * STEP);
      save(pane);
    });
  }

  // Runs at start, when the window or its zoom changes, and when the mail tab is shown again.
  new ResizeObserver(() => { if (view.clientWidth) show(fitWidths(wanted, view.clientWidth)); }).observe(view);
}
