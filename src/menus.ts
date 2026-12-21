/** Dropdown menu bar in the style of The Bat!: each menu is a list of actions or separators. */
export interface MenuItem { label: string; icon?: string; hint?: string; run?: () => void; disabled?: boolean; sep?: boolean }
export type MenuDef = Record<string, () => MenuItem[]>;

export function mountMenus(bar: HTMLElement, defs: MenuDef): void {
  let pop: HTMLElement | null = null;
  const close = () => { pop?.remove(); pop = null; bar.querySelectorAll(".menu-item").forEach((m) => m.classList.remove("open")); };
  const open = (item: HTMLElement) => {
    close();
    const items = defs[item.dataset.menu ?? ""]?.() ?? [];
    pop = document.createElement("div");
    pop.setAttribute("role", "menu");
    pop.className = "menu-pop";
    for (const it of items) {
      if (it.sep) { pop.appendChild(Object.assign(document.createElement("hr"), { className: "menu-sep" })); continue; }
      const b = document.createElement("button");
      b.setAttribute("role", "menuitem");
      b.className = "menu-entry";
      b.disabled = !!it.disabled || !it.run;
      const l = document.createElement("span"); l.textContent = it.icon ? `${it.icon} ${it.label}` : it.label;
      const h = document.createElement("span"); h.textContent = it.hint ?? ""; h.className = "menu-hint";
      b.append(l, h);
      b.addEventListener("click", () => { close(); it.run?.(); });
      pop.appendChild(b);
    }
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
