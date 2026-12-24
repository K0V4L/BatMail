/**
 * Asks a yes/no question; true only when the user agreed.
 *
 * Always await it. In the app the dialog plugin replaces `window.confirm` with a function that
 * returns a promise, and a promise is truthy: `if (!window.confirm(…))` never stops anything.
 * In a browser `window.confirm` answers at once. A question that could not be shown means "no".
 */
export async function confirmed(question: string): Promise<boolean> {
  try {
    return (await (window.confirm(question) as boolean | Promise<boolean>)) === true;
  } catch (e) {
    console.error("confirm:", e);
    return false;
  }
}
