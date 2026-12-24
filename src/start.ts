// First code of the window. With an application password set, the mail program is loaded only
// after the password was given; until then the database is closed.
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { showAbout } from "./about";
import { askAppPassword } from "./lock-screen";
import { appLock, runtimeName } from "./lib/backend";
import { composeTarget } from "./lib/compose-window";
import { initTheme } from "./theme";
import { appVersion } from "./updates";

// "About StormBOX" in the macOS menu bar; also while the password is being asked for.
if (isTauri() && !composeTarget(location.search)) {
  void listen("show-about", async () => showAbout(await appVersion(), runtimeName()));
}

async function start(): Promise<void> {
  if (isTauri() && (await appLock.status()).locked) {
    initTheme();
    await askAppPassword(appLock.unlock, appLock.startOver);
  }
  await import("./main");
}
void start();
