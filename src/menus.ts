/** Dropdown menu bar in the style of The Bat!: each menu is a list of actions or separators. */
export interface MenuItem { label: string; icon?: string; iconClass?: string; hint?: string; run?: () => void; disabled?: boolean; sep?: boolean;
  /** Submenu, opened by clicking the entry. */
  items?: () => MenuItem[];
  /** Shows the effect while the pointer is on the entry; `endPreview` undoes it. */
  preview?: () => void; endPreview?: () => void }
export type MenuDef = Record<string, () => MenuItem[]>;

export function mountMenus(bar: HTMLElement, defs: MenuDef): void {
  let pop: HTMLElement | null = null;
  let sub: HTMLElement | null = null;
  let endPreview: (() => void) | null = null;
  const stopPreview = () => { endPreview?.(); endPreview = null; };
  const closeSub = () => { stopPreview(); sub?.remove(); sub = null; pop?.querySelector("[aria-expanded=true]")?.setAttribute("aria-expanded", "false"); };
  const close = () => { closeSub(); pop?.remove(); pop = null; bar.querySelectorAll(".menu-item").forEach((m) => m.classList.remove("open")); };
  const build = (items: MenuItem[]): HTMLElement => {
    const pop = document.createElement("div");
    pop.setAttribute("role", "menu");
    pop.className = "menu-pop";
    for (const it of items) {
      if (it.sep) { pop.appendChild(Object.assign(document.createElement("hr"), { className: "menu-sep" })); continue; }
      const b = document.createElement("button");
      b.setAttribute("role", "menuitem");
      b.className = "menu-entry";
      b.disabled = !!it.disabled || !(it.run || it.items);
      const l = document.createElement("span");
      if (it.icon) {
        const ic = document.createElement("span"); ic.className = `menu-icon ${it.iconClass ?? ""}`; ic.setAttribute("aria-hidden", "true");
        if (it.icon === "trash") ic.append(trashIcon(14)); else ic.textContent = it.icon;
        l.append(ic, ` ${it.label}`);
      } else l.textContent = it.label;
      const h = document.createElement("span"); h.textContent = it.items ? "▸" : it.hint ?? ""; h.className = "menu-hint";
      b.append(l, h);
      if (it.items) {
        b.setAttribute("aria-haspopup", "menu");
        b.setAttribute("aria-expanded", "false");
        b.addEventListener("click", (e) => { e.stopPropagation(); if (b.getAttribute("aria-expanded") === "true") closeSub(); else openSub(b, it.items!()); });
      } else b.addEventListener("click", () => { close(); it.run?.(); });
      if (it.preview) {
        b.addEventListener("mouseenter", () => { stopPreview(); it.preview?.(); endPreview = it.endPreview ?? null; });
        b.addEventListener("mouseleave", stopPreview);
      }
      pop.appendChild(b);
    }
    return pop;
  };
  const openSub = (entry: HTMLElement, items: MenuItem[]) => {
    closeSub();
    sub = build(items);
    const r = entry.getBoundingClientRect();
    sub.style.left = `${r.right}px`;
    sub.style.top = `${r.top - 4}px`;
    document.body.appendChild(sub);
    entry.setAttribute("aria-expanded", "true");
  };
  const open = (item: HTMLElement) => {
    close();
    pop = build(defs[item.dataset.menu ?? ""]?.() ?? []);
    const r = item.getBoundingClientRect();
    pop.style.left = `${r.left}px`;
    pop.style.top = `${r.bottom}px`;
    document.body.appendChild(pop);
    item.classList.add("open");
  };
  bar.querySelectorAll<HTMLElement>(".menu-item").forEach((m) => {
    m.setAttribute("role", "button");
    m.addEventListener("click", (e) => { e.stopPropagation(); m.classList.contains("open") ? close() : open(m); });
    m.addEventListener("mouseenter", () => { if (pop) open(m); });
  });
  document.addEventListener("click", close);
  document.addEventListener("keydown", (e) => { if (e.key === "Escape") close(); });
}

/** Outline trash can drawn with currentColor, so CSS colour applies (an emoji 🗑 stays grey on macOS). */
export function trashIcon(size: number): SVGSVGElement {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  for (const [k, v] of Object.entries({ viewBox: "0 0 24 24", width: String(size), height: String(size), fill: "none", stroke: "currentColor", "stroke-width": "2", "stroke-linecap": "round", "stroke-linejoin": "round" })) svg.setAttribute(k, v);
  for (const d of ["M3 6h18", "M8 6V4h8v2", "M19 6l-1 14H6L5 6", "M10 11v6M14 11v6"]) {
    const p = document.createElementNS(ns, "path"); p.setAttribute("d", d); svg.appendChild(p);
  }
  return svg;
}
