"""End-to-end test of the application password and SmartBat in the real app (Linux).

Same setup as import_e2e.py: `xvfb-run -a tauri-driver &`, then `python3 tests/e2e/app_lock_e2e.py`.
Writes a note, sets a password, locks, checks that nothing of the mailbox can be read until the
right password is given, and that the app asks again after a restart.
"""
import json, os, shutil, time, urllib.error, urllib.request

APP = os.environ.get("BATMAIL_APP") or os.path.abspath(os.path.join(os.path.dirname(__file__), "../../target/debug/batmail"))
DATA = os.path.expanduser("~/.local/share/pl.k0v4l.batmail")
PASSWORD = "bardzo tajne"
shutil.rmtree(DATA, ignore_errors=True)


def req(method, path, body=None):
    r = urllib.request.Request("http://127.0.0.1:4444" + path, data=None if body is None else json.dumps(body).encode(),
                               method=method, headers={"Content-Type": "application/json"})
    try: return json.loads(urllib.request.urlopen(r, timeout=60).read() or b"{}")
    except urllib.error.HTTPError as e: print(path, body, e.read()[:600]); raise


sid = None


def start():
    global sid
    sid = req("POST", "/session", {"capabilities": {"alwaysMatch": {"tauri:options": {"application": APP}}}})["value"]["sessionId"]


def js(code): return req("POST", f"/session/{sid}/execute/sync", {"script": code, "args": []})["value"]
def el(css): return list(req("POST", f"/session/{sid}/element", {"using": "css selector", "value": css})["value"].values())[0]
def click(css): req("POST", f"/session/{sid}/element/{el(css)}/click", {})
def typ(css, s): req("POST", f"/session/{sid}/element/{el(css)}/value", {"text": s})
def has(css): return js(f"return !!document.querySelector({json.dumps(css)})")
def call(cmd): return js(f"return (async () => {{ try {{ return JSON.stringify(await window.__TAURI_INTERNALS__.invoke('{cmd}')); }} catch (e) {{ return 'ERR ' + e; }} }})()")


def wait(cond, what, secs=20):
    end = time.time() + secs
    while time.time() < end:
        try:
            if cond(): return
        except urllib.error.HTTPError: pass  # the page is being reloaded
        time.sleep(0.3)
    raise AssertionError(what)


def shot(name):
    if os.environ.get("SHOTS"):
        import base64
        with open(os.path.join(os.environ["SHOTS"], name), "wb") as f:
            f.write(base64.b64decode(req("GET", f"/session/{sid}/screenshot")["value"]))


try:
    start()
    wait(lambda: has("span.menu-item[data-menu=tools]") and has("#folder-tree *, [data-label]"), "the app did not start")
    click("span.menu-item[data-menu=tools]")
    js("[...document.querySelectorAll('[role=menuitem], .menu-pop button, button')].find(b => b.textContent.includes('SmartBat')).click()")
    wait(lambda: has("#notes-text"), "no notepad")
    typ("#notes-text", "Numer umowy 123")
    shot("notes.png")
    click("#notes-close")
    wait(lambda: "Numer umowy" in call("list_notes"), "the note was not saved")

    js("window.confirm = () => true")
    click("span.menu-item[data-menu=options]")
    js("[...document.querySelectorAll('[role=menuitem], .menu-pop button, button')].find(b => /Bezpieczeństwo/.test(b.textContent)).click()")
    wait(lambda: js("return document.querySelector('#lock-set')?.textContent.includes('Ustaw')"), "no password section")
    click("#lock-set")
    for i in (1, 2): typ(f"#sec-dialog label:nth-of-type({i}) input", PASSWORD)
    click("#sec-dialog button[type=submit]")
    wait(lambda: not has("#sec-dialog") and js("return document.querySelector('#lock-set').textContent.includes('Zmie')"), "the password was not set")
    shot("security.png")
    with open(os.path.join(DATA, "database.key")) as f: assert f.read().startswith("batmail-lock-1:"), "the key is not wrapped"
    with open(os.path.join(DATA, "batmail.sqlite"), "rb") as f: assert not f.read(16).startswith(b"SQLite format"), "the database is not encrypted"

    def locked():
        wait(lambda: has("#lock-password"), "no password screen")
        assert not has("[data-message]") and call("list_notes") == "[]" and call("list_accounts") == "[]", "the mailbox is open"
        typ("#lock-password", "nie to haslo")
        click("#lock-screen button")
        wait(lambda: js("return document.querySelector('#lock-status').textContent.includes('nieprawid')"), "a wrong password was not refused")
        assert call("list_notes") == "[]"
        shot("locked.png")
        # Encrypting now would replace the only record of the key.
        r = js("return (async () => { try { await window.__TAURI_INTERNALS__.invoke('set_db_encryption', { on: true }); return ''; } catch (e) { return String(e); } })()")
        assert "zablokowany" in r, r
        js("document.querySelector('#lock-password').value = ''")
        typ("#lock-password", PASSWORD)
        click("#lock-screen button")
        wait(lambda: not has("#lock-screen") and "Numer umowy" in call("list_notes"), "the right password did not open the mailbox")

    click("#lock-now")
    locked()
    req("DELETE", f"/session/{sid}")
    sid = None
    time.sleep(1)
    start()
    locked()

    # Forgotten password: the locked database is put aside, not deleted.
    call("app_lock")
    js("location.reload()")
    wait(lambda: has("#lock-password"), "no password screen")
    js("window.confirm = () => true; window.alert = () => {}")
    click("#lock-forgot")
    wait(lambda: not has("#lock-screen") and call("list_notes") == "[]", "no empty mailbox")
    assert os.path.exists(os.path.join(DATA, "batmail.sqlite.locked-1")) and os.path.exists(os.path.join(DATA, "batmail.sqlite.locked-1.key"))
    print("OK")
finally:
    if sid: req("DELETE", f"/session/{sid}")
