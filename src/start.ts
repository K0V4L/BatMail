// First code of the window. With an application password set, the mail program is loaded only
// after the password was given; until then the database is closed.
import { isTauri } from "@tauri-apps/api/core";
import { askAppPassword } from "./lock-screen";
import { appLock } from "./lib/backend";
import { initTheme } from "./theme";

async function start(): Promise<void> {
  if (isTauri() && (await appLock.status()).locked) {
    initTheme();
    await askAppPassword(appLock.unlock, appLock.startOver);
  }
  await import("./main");
}
void start();
