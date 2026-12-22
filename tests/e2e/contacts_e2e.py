"""End-to-end test of the extended address book and writing to a group in the real app (Linux).

Same setup as import_e2e.py: `xvfb-run -a tauri-driver &`, then `python3 tests/e2e/contacts_e2e.py`.
Creates a hidden group, adds two contacts with extra fields to it, checks that the fields survive
a basic edit, that "Write to group" puts the members in Bcc only, and that typing the group's name
in To offers the group and moves its members to Bcc. Export and import use system file dialogs,
which this test cannot drive; their formats are covered by the Rust tests.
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

    click("[data-tab=contacts]")
    time.sleep(1)
    typ("#group-name", "Klub książki")
    assert js("return document.getElementById('group-hidden').checked"), "new groups hide recipients"
    click("#btn-group-save")
    wait(lambda: "Klub książki" in text("#contact-group-filter"), "group in the filter")

    def add(name, email, extra, mobile, company):
        click("#btn-contact-new")
        time.sleep(0.3)
        typ("#contact-name", name)
        typ("#contact-email", email)
        typ("#contact-emails", extra)
        typ("#contact-phone-mobile", mobile)
        typ("#contact-company", company)
        js("const d = document.getElementById('contact-birthday'); d.value = '1990-01-15';")
        # The group being viewed is ticked for a new contact.
        assert js("return [...document.querySelectorAll('[data-group-check]')].every(x => x.checked)"), "group pre-ticked"
        click("#btn-contact-save")
        wait(lambda: text("#contact-status") in ("Zapisano.", "Saved."), f"saved {email}")

    add("Anna Nowak", "anna@klient.pl", "anna.prywatna@example.com", "+48 600 100 200", "Klient Sp. z o.o.")
    add("Bartek Zieliński", "bartek@example.com", "", "", "Firma B")
    wait(lambda: "(2)" in text("#contact-group-filter"), "two members")
    assert "Klient Sp. z o.o." in text("#contact-list")
    print("list:", " ".join(text("#contact-list").split()))

    # Open Anna again: every field is there.
    js("document.querySelector('[data-contact]').click()")
    wait(lambda: val("#contact-email") == "anna@klient.pl", "Anna opened")
    assert val("#contact-emails") == "anna.prywatna@example.com"
    assert val("#contact-phone-mobile") == "+48 600 100 200"
    assert val("#contact-birthday") == "1990-01-15"

    # An address already used by another contact is refused.
    click("#btn-contact-new")
    time.sleep(0.3)
    typ("#contact-name", "Duplikat")
    typ("#contact-email", "nowy@example.com")
    typ("#contact-emails", "ANNA.prywatna@example.com")
    click("#btn-contact-save")
    wait(lambda: "inny kontakt" in text("#contact-status"), "duplicate address refused")
    print("duplicate:", text("#contact-status"))

    # "New group" switches the editor to creating a second group (not renaming the first).
    click("#btn-group-new")
    time.sleep(0.5)
    assert val("#group-name") == ""
    typ("#group-name", "Rodzina")
    js("document.getElementById('group-hidden').checked = false")
    click("#btn-group-save")
    wait(lambda: "Rodzina" in text("#contact-group-filter") and "Klub książki" in text("#contact-group-filter"), "two groups")

    # Back to the first group for the rest.
    js("const s = document.getElementById('contact-group-filter'); s.value = [...s.options].find(o => o.text.startsWith('Klub')).value; s.dispatchEvent(new Event('change'))")
    wait(lambda: val("#group-name") == "Klub książki", "first group selected")
    js("document.querySelector('[data-contact]').click()")
    wait(lambda: val("#contact-email") == "anna@klient.pl", "Anna opened again")

    # Write to the hidden group: members in Bcc, nobody in To.
    click("#btn-group-write")
    wait(lambda: val("#comp-bcc") != "", "composer has Bcc")
    assert val("#comp-to") == "", val("#comp-to")
    assert val("#comp-bcc") == "anna@klient.pl, bartek@example.com", val("#comp-bcc")
    print("bcc:", val("#comp-bcc"))

    # Typing the group's name in To offers the group; picking it moves members to Bcc.
    clear("#comp-bcc")
    typ("#comp-to", "klu")
    wait(lambda: js("return !!document.querySelector('#to-suggestions [data-group]')"), "group suggested")
    print("suggestion:", " ".join(text("#to-suggestions").split()))
    js("document.querySelector('#to-suggestions [data-group]').dispatchEvent(new MouseEvent('mousedown', {bubbles: true}))")
    wait(lambda: val("#comp-bcc") == "anna@klient.pl, bartek@example.com", "group moved to Bcc")
    assert val("#comp-to") == ""
    print("status:", text("#comp-status"))

    # An extra address of a saved contact is suggested too.
    clear("#comp-to")
    typ("#comp-to", "prywatna")
    wait(lambda: "anna.prywatna@example.com" in text("#to-suggestions"), "extra address suggested")
    print("E2E OK")
finally:
    if sid:
        req("DELETE", f"/session/{sid}")
