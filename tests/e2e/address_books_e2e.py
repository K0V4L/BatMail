"""End-to-end test of shared address books and LDAP directories in the real app (Linux).

Same setup as import_e2e.py: `xvfb-run -a tauri-driver &`, then `python3 tests/e2e/address_books_e2e.py`.
Creates a shared book, moves a contact there, and looks it up from the recipient field. With
BATMAIL_LDAP="host port base user password" it also adds that directory (TLS from the first byte; for
directories the app also trusts the certificates in SSL_CERT_FILE) and searches it for BATMAIL_LDAP_FIND.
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
    def text(css): return js(f"return document.querySelector({json.dumps(css)}).textContent")
    def val(css): return js(f"return document.querySelector({json.dumps(css)}).value")
    def click(css): req("POST", S + f"/element/{el(css)}/click", {})
    def typ(css, s):
        if s: req("POST", S + f"/element/{el(css)}/value", {"text": s})
    def clear(css): req("POST", S + f"/element/{el(css)}/clear", {})
    def wait(cond, what, secs=30):
        end = time.time() + secs
        while time.time() < end:
            if cond(): return
            time.sleep(0.3)
        raise AssertionError(what)

    def menu(label): js(f"[...document.querySelectorAll('.context-pop button')].find(b => b.textContent.startsWith({json.dumps(label)})).click()")
    def field(label): return f"//div[@id='sec-dialog']//label[contains(., '{label}')]//input"
    def typ_dialog(label, s):
        wait(lambda: js("return !!document.querySelector('#sec-dialog')"), "no dialog for " + label)
        e = list(req("POST", S + "/element", {"using": "xpath", "value": field(label)})["value"].values())[0]
        req("POST", S + f"/element/{e}/value", {"text": s})
    def shot(name):
        if os.environ.get("SHOTS"):
            import base64
            with open(os.path.join(os.environ["SHOTS"], name), "wb") as f:
                f.write(base64.b64decode(req("GET", S + "/screenshot")["value"]))

    js("window.confirm = () => true")
    click("[data-tab=contacts]")
    wait(lambda: "Książka tego konta" in text("#contact-book"), "the account's own book")
    typ("#contact-name", "Ola Firmowa")
    typ("#contact-email", "ola@firma.pl")
    click("#btn-contact-save")
    wait(lambda: "Ola Firmowa" in text("#contact-list"), "contact saved")

    click("#btn-books")
    menu("Nowa książka")
    typ_dialog("Nazwa", "Firma")
    click("#sec-dialog button[type=submit]")
    wait(lambda: "Firma (0)" in text("#contact-book") and val("#contact-book") != "", "shared book created and shown")
    assert "Ola" not in text("#contact-list")

    js("const s = document.getElementById('contact-book'); s.value = ''; s.dispatchEvent(new Event('change'))")
    wait(lambda: "Ola Firmowa" in text("#contact-list"), "back in the own book")
    js("document.querySelector('[data-contact]').click()")
    wait(lambda: val("#contact-email") == "ola@firma.pl", "contact opened")
    click("#btn-contact-move")
    click("#sec-dialog button[type=submit]")
    wait(lambda: "Firma (1)" in text("#contact-book") and "Ola" not in text("#contact-list"), "contact moved")
    shot("books.png")

    # The recipient field knows the shared book.
    js("document.querySelector('[data-tab=mail]').click()")
    click("#btn-compose-new")
    time.sleep(1)
    typ("#comp-to", "ola")
    wait(lambda: "ola@firma.pl" in text("#to-suggestions"), "suggestion from the shared book")

    if os.environ.get("BATMAIL_LDAP"):
        host, port, base, user, password = os.environ["BATMAIL_LDAP"].split()
        query = os.environ["BATMAIL_LDAP_FIND"]
        click("[data-tab=contacts]")
        click("#btn-books")
        menu("Nowy katalog")
        for label, value in (("Nazwa", "Katalog"), ("Serwer", host), ("Port", port), ("Baza", base), ("Login", user), ("Hasło", "zle")): typ_dialog(label, value)
        js("[...document.querySelectorAll('#sec-dialog input[type=checkbox]')][0].click()")
        click("#sec-dialog button[type=submit]")
        wait(lambda: "hasło" in text("#sec-dialog [role=status]"), "a wrong password was not refused")
        js("document.querySelector('#sec-dialog input[type=password]').value = ''")
        typ_dialog("Hasło", password)
        click("#sec-dialog button[type=submit]")
        wait(lambda: "LDAP: Katalog" in text("#contact-book") and val("#contact-book").startswith("ldap:"), "directory saved")
        typ("#contact-filter", query)
        wait(lambda: js("return document.querySelectorAll('[data-person]').length") > 0, "nobody found: " + text("#contact-list"))
        js("document.querySelector('[data-person]').click()")
        email = val("#contact-email")
        shot("ldap.png")
        click("#btn-contact-save")
        clear("#contact-filter")
        js("document.getElementById('contact-filter').dispatchEvent(new Event('input'))")
        wait(lambda: val("#contact-book") == "" and email in text("#contact-list"), "person saved in the own book")
    print("OK" if os.environ.get("BATMAIL_LDAP") else "OK (without LDAP)")
finally:
    if sid:
        req("DELETE", f"/session/{sid}")
