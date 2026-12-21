"""End-to-end smoke test of Account > New… (IMAP/SMTP account) in the real app (Linux).

Same setup as import_e2e.py: `xvfb-run -a tauri-driver &`, then `python3 tests/e2e/accounts_e2e.py`.
Fills the wizard for a WP address (servers come from the provider list), saves it, checks the
account shows in the tree and the Accounts tab, and that getting mail reports the login problem
for that account (there is no real server here). Then deletes the account again.
"""
import json, time, urllib.request, os, shutil

APP = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../target/debug/batmail"))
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
    # textContent, so elements of a hidden tab can be read too
    def text(css): return js(f"return document.querySelector({json.dumps(css)}).textContent")
    def click(css): req("POST", S + f"/element/{el(css)}/click", {})
    def typ(css, s): req("POST", S + f"/element/{el(css)}/value", {"text": s})
    def wait(cond, what, secs=60):
        end = time.time() + secs
        while time.time() < end:
            if cond(): return
            time.sleep(0.5)
        raise AssertionError(what)

    click("[data-tab=accounts]")
    time.sleep(1)
    click("#ma-new")
    time.sleep(0.5)
    typ("#ma-email", "jan.e2e@wp.pl")
    wait(lambda: js("return document.getElementById('ma-imap-host').value") == "imap.wp.pl", "preset fills IMAP")
    assert js("return document.getElementById('ma-smtp-host').value") == "smtp.wp.pl"
    assert js("return document.getElementById('ma-smtp-port').value") == "465"
    print("note:", text("#ma-note"))
    # Saving without a password is refused by the core.
    click("#ma-save")
    wait(lambda: "hasło" in text("#ma-status"), "password required")
    typ("#ma-name", "Jan E2E")
    typ("#ma-password", "nie-prawdziwe")
    click("#ma-save")
    wait(lambda: js("return document.getElementById('ma-dialog').classList.contains('hidden')"), "dialog closes")
    wait(lambda: "jan.e2e@wp.pl" in text("#folder-tree"), "account in the tree")
    print("tree:", " ".join(text("#folder-tree").split()))
    # The first mail check runs right away; with no reachable server it reports the account's error.
    wait(lambda: "jan.e2e@wp.pl" in text("#mailcheck-status"), "mail check reports the account", 120)
    print("mail check:", text("#mailcheck-status"))
    assert "Błąd" in text("#mailcheck-status")
    from_options = js("return Array.from(document.getElementById('comp-from').options).map(o => o.value)")
    assert "__acct_jan.e2e@wp.pl" in from_options, from_options
    listing = text("#acc-list")
    print("accounts tab:", " ".join(listing.split()))
    assert "IMAP" in listing
    # Properties: the address is fixed, the password field says it is kept.
    click("[data-edit-account='jan.e2e@wp.pl']")
    time.sleep(0.5)
    assert js("return document.getElementById('ma-email').readOnly") is True
    assert "Pęku kluczy" in js("return document.getElementById('ma-password').placeholder")
    click("#ma-cancel")
    # Delete it again (accept the confirm dialog).
    js("window.confirm = () => true")
    acc_id = js("return document.querySelector(\"#acc-list [data-edit-account='jan.e2e@wp.pl']\").parentElement.querySelector('[data-delete-account]').dataset.deleteAccount")
    click(f"[data-delete-account='{acc_id}']")
    wait(lambda: "jan.e2e@wp.pl" not in text("#folder-tree"), "account removed from the tree")
    assert not os.path.exists(os.path.join(DATA, "passwords")) or not os.listdir(os.path.join(DATA, "passwords"))
    print("OK")
finally:
    if sid:
        req("DELETE", f"/session/{sid}")
