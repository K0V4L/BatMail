// @vitest-environment happy-dom
import { expect, it, vi } from "vitest";
import { mountMenus } from "../src/menus";

it("opens a submenu on click, previews on hover and undoes the preview", () => {
  document.body.innerHTML = '<div id="bar"><span class="menu-item" data-menu="view">V</span></div>';
  const shown: string[] = [];
  const run = vi.fn();
  mountMenus(document.getElementById("bar")!, {
    view: () => [{ label: "Themes", items: () => ["a", "b"].map((id) => ({ label: id, run: () => run(id), preview: () => shown.push(id), endPreview: () => shown.push("-") })) }],
  });
  const entries = () => [...document.querySelectorAll<HTMLElement>(".menu-entry")];
  document.querySelector<HTMLElement>(".menu-item")!.click();
  expect(entries()).toHaveLength(1);
  entries()[0].click();
  expect(entries()).toHaveLength(3);
  entries()[1].dispatchEvent(new MouseEvent("mouseenter"));
  entries()[1].dispatchEvent(new MouseEvent("mouseleave"));
  entries()[2].dispatchEvent(new MouseEvent("mouseenter"));
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  expect(shown).toEqual(["a", "-", "b", "-"]);
  expect(entries()).toHaveLength(0);
  expect(run).not.toHaveBeenCalled();

  document.querySelector<HTMLElement>(".menu-item")!.click();
  entries()[0].click();
  entries()[2].click();
  expect(run).toHaveBeenCalledWith("b");
  expect(entries()).toHaveLength(0);
});
