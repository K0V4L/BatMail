"""End-to-end test of the HTML reader, the Image Download Manager and database encryption in the
real app (Linux, same setup as import_e2e.py: tauri-driver on :4444, `npx tauri build --debug
--no-bundle`).

Starts from a fresh data dir (demo mailbox), opens the demo newsletter and checks that it is shown
as HTML in a sandboxed frame with no script, form or remote image, that the inline cid: logo is
there, that "Show images" asks Rust for the remote ones (example.invalid fails, so they stay out),
that trusting the sender is remembered, and that encrypting and decrypting the database keeps the
mail readable and the file unreadable without the key.
"""
import json, time, urllib.request, os, shutil

APP = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../target/debug/batmail"))
DATA = os.path.expanduser("~/.local/share/pl.k0v4l.batmail")
DB = os.path.join(DATA, "batmail.sqlite")
shutil.rmtree(DATA, ignore_errors=True)


def req(method, path, body=None):
    r = urllib.request.Request("http://127.0.0.1:4444" + path, data=None if body is None else json.dumps(body).encode(),
                               method=method, headers={"Content-Type": "application/json"})
    return json.loads(urllib.request.urlopen(r, timeout=60).read() or b"{}")


def header():
    with open(DB, "rb") as f:
        return f.read(16)


sid = None
try:
    sid = req("POST", "/session", {"capabilities": {"alwaysMatch": {"tauri:options": {"application": APP}}}})["value"]["sessionId"]
    S = f"/session/{sid}"
    time.sleep(3)

    def js(script, *args):
        return req("POST", S + "/execute/sync", {"script": script, "args": list(args)})["value"]

    def click_in_message(selector):
        """A real click (a user gesture) on an element inside the message frame."""
        frame = req("POST", S + "/element", {"using": "css selector", "value": "#reader-html iframe"})["value"]
        req("POST", S + "/frame", {"id": frame})
        try:
            el = req("POST", S + "/element", {"using": "css selector", "value": selector})["value"]
            req("POST", S + f"/element/{list(el.values())[0]}/click", {})
        finally:
            req("POST", S + "/frame/parent", {})

    def wait(script, timeout=10):
        end = time.time() + timeout
        while time.time() < end:
            v = js(script)
            if v:
                return v
            time.sleep(0.3)
        raise AssertionError("timeout: " + script)

    def open_security():
        js("document.querySelector('[data-menu=\"options\"]').click()")
        js("[...document.querySelectorAll('.menu-pop [role=\"menuitem\"]')].find(b => b.textContent.includes('Bezpieczeństwo')).click()")

    js("localStorage.removeItem('batmail.images'); localStorage.removeItem('batmail.reader.format')")
    js("[...document.querySelectorAll('#msg-rows [data-id]')].find(r => r.textContent.includes('Nowości grudnia')).click()")
    wait("return document.querySelector('#reader-html iframe')?.contentDocument?.body?.textContent.includes('Rabat')")
    wait("return [...document.querySelector('#reader-html iframe').contentDocument.images].some(i => i.src.startsWith('data:image/png'))")
    frame = js("""const f = document.querySelector('#reader-html iframe'); const d = f.contentDocument;
        return {sandbox: f.getAttribute('sandbox'), csp: d.querySelector('meta[http-equiv]').content,
                scripts: d.scripts.length, forms: d.forms.length, inputs: d.querySelectorAll('input').length,
                imgs: [...d.images].map(i => i.getAttribute('src') ? i.getAttribute('src').slice(0, 22) : 'blocked'),
                height: f.getBoundingClientRect().height, text: document.querySelector('#reader-body').classList.contains('hidden')}""")
    print("frame:", frame)
    assert frame["sandbox"] == "allow-same-origin allow-top-navigation-by-user-activation", frame
    assert "default-src 'none'" in frame["csp"] and "img-src data:" in frame["csp"]
    assert frame["scripts"] == 0 and frame["forms"] == 0 and frame["inputs"] == 0
    assert frame["imgs"] == ["data:image/png;base64,", "blocked"], frame["imgs"]
    assert frame["height"] > 150 and frame["text"] is True
    bar = js("return document.querySelector('#reader-images').textContent.replace(/\\s+/g, ' ').trim()")
    print("bar:", bar)
    assert "Zablokowano zdalne obrazki (2)" in bar

    # A clicked link asks to navigate the window; the app stops it and hands the address to the
    # browser (xdg-open here; run tauri-driver with a logging xdg-open first in PATH, see LINK_LOG).
    log = os.environ.get("LINK_LOG")
    click_in_message("a.btn")
    time.sleep(1.5)
    still = js("return location.protocol !== 'https:' && document.querySelector('#reader-html iframe').contentDocument.body.textContent.includes('Rabat')")
    print("window kept the message:", still)
    assert still
    if log:
        opened = open(log).read().split()
        print("opened in browser:", opened)
        assert opened == ["https://example.com/promocja"], opened
    click_in_message("a[href^='mailto:']")
    to = wait("const p = document.querySelector('#composer-pane'); return !p.classList.contains('hidden') && document.querySelector('#comp-to').value")
    print("mailto ->", to)
    assert to == "pomoc@sklep.example"
    js("document.querySelector('#btn-close-composer').click()")

    # Show images: Rust tries example.invalid, which does not resolve; the images stay out.
    js("document.querySelector('#reader-images button[data-img=\"show\"]').click()")
    bar = wait("const t = document.querySelector('#reader-images').textContent; return t.includes('pobrane') && t")
    print("after show:", " ".join(bar.split()))
    assert "0 z 2" in bar

    # Trust the sender: remembered in the settings and listed in the security section.
    js("[...document.querySelectorAll('#msg-rows [data-id]')].find(r => r.textContent.includes('Faktura VAT')).click()")
    time.sleep(1)
    js("[...document.querySelectorAll('#msg-rows [data-id]')].find(r => r.textContent.includes('Nowości grudnia')).click()")
    wait("return document.querySelector('#reader-images button[data-img=\"sender\"]')")
    js("document.querySelector('#reader-images button[data-img=\"sender\"]').click()")
    policy = json.loads(js("return localStorage.getItem('batmail.images')"))
    print("policy:", policy)
    assert policy["senders"] == ["newsletter@sklep.example"]
    wait("return document.querySelector('#reader-images').textContent.includes('Zaufany nadawca')")

    # Text view.
    js("document.querySelector('#reader-format button[data-format=\"text\"]').click()")
    assert js("return document.querySelector('#reader-html').classList.contains('hidden') && document.querySelector('#reader-body').textContent.includes('Zobacz ofertę: https://example.com/promocja')")
    js("document.querySelector('#reader-format button[data-format=\"html\"]').click()")

    # Encryption on: the file no longer starts with the SQLite header; mail still opens.
    assert header() == b"SQLite format 3\x00"
    js("window.confirm = () => true")
    open_security()
    wait("return document.querySelector('#enc-toggle').textContent.includes('Zaszyfruj')")
    assert "newsletter@sklep.example" in js("return document.querySelector('#img-trusted').textContent")
    js("document.querySelector('#enc-toggle').click()")
    state = wait("const t = document.querySelector('#enc-state').textContent; return t.includes('jest zaszyfrowana') && t", 30)
    print("encrypted:", state, header()[:8])
    assert header() != b"SQLite format 3\x00"
    assert os.path.exists(os.path.join(DATA, "database.key"))
    # Restart: the encrypted database opens with the stored key.
    req("DELETE", f"/session/{sid}")
    time.sleep(1)
    sid = req("POST", "/session", {"capabilities": {"alwaysMatch": {"tauri:options": {"application": APP}}}})["value"]["sessionId"]
    S = f"/session/{sid}"
    time.sleep(3)
    js("window.confirm = () => true")
    js("[...document.querySelectorAll('#msg-rows [data-id]')].find(r => r.textContent.includes('Faktura VAT')).click()")
    wait("return document.querySelector('#reader-body').textContent.includes('fakturę za grudzień')")
    print("reopened encrypted database")

    # And off again.
    open_security()
    wait("return document.querySelector('#enc-toggle').textContent.includes('Wyłącz')")
    js("document.querySelector('#enc-toggle').click()")
    wait("return document.querySelector('#enc-state').textContent.includes('nie jest szyfrowana')", 30)
    assert header() == b"SQLite format 3\x00"
    assert not os.path.exists(os.path.join(DATA, "database.key"))
    print("OK")
finally:
    if sid:
        req("DELETE", f"/session/{sid}")
