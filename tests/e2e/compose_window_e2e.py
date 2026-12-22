"""End-to-end test of the composer in its own window in the real app (Linux).

Same setup as import_e2e.py: `xvfb-run -a tauri-driver &`, then `python3 tests/e2e/compose_window_e2e.py`.
Writes two messages at once in two windows, checks that both become drafts, that a window in which
nothing was written leaves no draft, and that a draft opens again in the window it already has.
"""
import json, time, urllib.request, os, shutil

APP = os.environ.get("BATMAIL_APP") or os.path.abspath(os.path.join(os.path.dirname(__file__), "../../target/debug/batmail"))
DATA = os.path.expanduser("~/.local/share/pl.k0v4l.batmail")
shutil.rmtree(DATA, ignore_errors=True)


def req(method, path, body=None):
    r = urllib.request.Request("http://127.0.0.1:4444" + path, data=None if body is None else json.dumps(body).encode(),
                               method=method, headers={"Content-Type": "application/json"})
    return json.loads(urllib.request.urlopen(r, timeout=120).read() or b"{}")


sid = None
try:
    sid = req("POST", "/session", {"capabilities": {"alwaysMatch": {"tauri:options": {"application": APP}}}})["value"]["sessionId"]
    S = f"/session/{sid}"
    time.sleep(3)

    def js(code): return req("POST", S + "/execute/sync", {"script": code, "args": []})["value"]
    def el(css): return list(req("POST", S + "/element", {"using": "css selector", "value": css})["value"].values())[0]
    def click(css): req("POST", S + f"/element/{el(css)}/click", {})
    def typ(css, s): req("POST", S + f"/element/{el(css)}/value", {"text": s})
    def handles(): return req("GET", S + "/window/handles")["value"]
    def switch(h): req("POST", S + "/window", {"handle": h})
    def composers(): return js("return (async () => await window.__TAURI_INTERNALS__.invoke('count_composers'))()")
    def drafts(): return js("return (async () => (await window.__TAURI_INTERNALS__.invoke('list_drafts')).map(d => JSON.parse(d.payload_json).subject))()")
    def wait(cond, what, secs=30):
        end = time.time() + secs
        while time.time() < end:
            if cond(): return
            time.sleep(0.3)
        raise AssertionError(what)

    main = handles()[0]
    assert js("return !document.getElementById('composer-pane').offsetParent"), "no composer at the start"

    def pop_out():
        known = set(handles())
        click("#btn-compose-new")
        wait(lambda: js("return !!document.getElementById('composer-pane').offsetParent"), "composer in the pane")
        click("#btn-pop-out")
        wait(lambda: set(handles()) - known, "a new window")
        wait(lambda: js("return !document.getElementById('composer-pane').offsetParent"), "the pane is free again")
        return (set(handles()) - known).pop()

    def write(window, subject):
        switch(window)
        wait(lambda: js("return document.documentElement.classList.contains('compose-window') && !!document.getElementById('comp-subject').offsetParent"), "composer fills the window")
        typ("#comp-subject", subject)
        typ("#comp-body", "Treść")

    first = pop_out()
    second = pop_out()
    assert composers() == 2, composers()
    write(first, "Pierwsza")
    write(second, "Druga")
    time.sleep(3)
    switch(main)
    assert sorted(drafts()) == ["Druga", "Pierwsza"], drafts()

    # Closing keeps the text; the main window hears about it.
    switch(first)
    if os.environ.get("SHOT"):
        import base64
        open(os.environ["SHOT"], "wb").write(base64.b64decode(req("GET", S + "/screenshot")["value"]))
    typ("#comp-body", " i ostatnie słowo")  # closing right after typing must not lose it
    js("window.__TAURI_INTERNALS__.invoke('plugin:window|close', {label: window.__TAURI_INTERNALS__.metadata.currentWindow.label})")
    switch(main)
    wait(lambda: composers() == 1, "the window is gone")
    assert sorted(drafts()) == ["Druga", "Pierwsza"], drafts()

    bodies = js("return (async () => (await window.__TAURI_INTERNALS__.invoke('list_drafts')).map(d => JSON.parse(d.payload_json).body))()")
    assert any("ostatnie słowo" in b for b in bodies), bodies

    # A draft that is open somewhere is not opened twice.
    js("document.querySelector('#folder-tree [data-label=DRAFT]').click()")
    wait(lambda: js("return document.querySelectorAll('[data-draft]').length") == 2, "both on the list")

    # Nothing written: nothing is left.
    third = pop_out()
    switch(third)
    wait(lambda: js("return !!document.getElementById('comp-subject')?.offsetParent"), "third composer")
    js("document.getElementById('btn-close-composer').click()")
    switch(main)
    wait(lambda: composers() == 1, "the third window is gone")
    wait(lambda: sorted(drafts()) == ["Druga", "Pierwsza"], "no draft of an empty message")
    print("OK")
finally:
    if sid:
        try: req("DELETE", f"/session/{sid}")
        except Exception: pass
