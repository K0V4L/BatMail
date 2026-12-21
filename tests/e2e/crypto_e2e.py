"""End-to-end test of OpenPGP in the real app (Linux, same setup as import_e2e.py).

Imports keys made by GnuPG (fixtures of the Rust tests), imports a PGP/MIME message that GnuPG
signed and encrypted, decrypts it through the passphrase dialog and checks the security bar,
then creates a new key in the Keys tab.
"""
import json, os, shutil, time, urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../.."))
APP = os.path.join(ROOT, "target/debug/batmail")
FIX = os.path.join(ROOT, "crates/batmail-core/src/crypto/fixtures")
DATA = os.path.expanduser("~/.local/share/pl.k0v4l.batmail")
MBOX = "/tmp/batmail-crypto-e2e.mbox"
shutil.rmtree(DATA, ignore_errors=True)

with open(MBOX, "wb") as f:
    for name in ["pgp-encrypted-from-gnupg.eml", "pgp-signed-from-gnupg.eml"]:
        f.write(b"From bob@example.org Mon Dec 21 10:00:00 2026\n")
        f.write(open(os.path.join(FIX, name), "rb").read().replace(b"\r\n", b"\n"))
        f.write(b"\n")


def req(method, path, body=None):
    r = urllib.request.Request("http://127.0.0.1:4444" + path, data=None if body is None else json.dumps(body).encode(),
                               method=method, headers={"Content-Type": "application/json"})
    return json.loads(urllib.request.urlopen(r, timeout=120).read() or b"{}")


sid = None
try:
    sid = req("POST", "/session", {"capabilities": {"alwaysMatch": {"tauri:options": {"application": APP}}}})["value"]["sessionId"]
    S = f"/session/{sid}"
    time.sleep(3)

    def js(script, *args):
        return req("POST", S + "/execute/sync", {"script": script, "args": list(args)})["value"]

    def js_async(script, *args):
        return req("POST", S + "/execute/async", {"script": script, "args": list(args)})["value"]

    def wait(script, timeout=20):
        end = time.time() + timeout
        while time.time() < end:
            v = js(script)
            if v:
                return v
            time.sleep(0.3)
        raise AssertionError("timeout: " + script)

    for key in ["pgp-alice-secret.asc", "pgp-bob-public.asc"]:
        text = open(os.path.join(FIX, key)).read()
        out = js_async("const [t, done] = arguments; window.__TAURI_INTERNALS__.invoke('crypto_import_text', {text: t}).then(done, e => done('ERR ' + e))", text)
        print("import", key, out)
        assert out["report"]["added"] == 1, out

    el = list(req("POST", S + "/element", {"using": "css selector", "value": "#import-file"})["value"].values())[0]
    req("POST", S + f"/element/{el}/value", {"text": MBOX})
    wait("return document.querySelectorAll('#msg-rows [data-id]').length === 2")
    rows = js("return [...document.querySelectorAll('#msg-rows [data-id]')].map(r => r.textContent.replace(/\\s+/g, ' '))")
    print("rows:", rows)
    assert any("Wiadomość zaszyfrowana" in r for r in rows), rows

    # Encrypted message: locked until the passphrase is entered.
    js("[...document.querySelectorAll('#msg-rows [data-id]')].find(r => r.textContent.includes('zaszyfrowana')).click()")
    bar = wait("const b = document.querySelector('#reader-security'); return b && b.textContent.includes('zaszyfrowana') && b.textContent")
    print("bar (locked):", bar)
    js("document.querySelector('#sec-decrypt').click()")
    wait("return document.querySelector('#sec-dialog input[type=password]')")
    js("const i = document.querySelector('#sec-dialog input[type=password]'); i.value = 'wrong-pass'; i.form.requestSubmit()")
    err = wait("const p = document.querySelector('#sec-dialog [role=status]'); return p && p.textContent")
    print("wrong passphrase:", err)
    assert "Nieprawidłowe" in err
    js("const i = document.querySelector('#sec-dialog input[type=password]'); i.value = 'alice-pass-1'; i.form.requestSubmit()")
    body = wait("const b = document.querySelector('#reader-body').textContent; return b.includes('Od Boba') && b")
    bar = js("return document.querySelector('#reader-security').textContent")
    print("body:", body.strip(), "| bar:", bar)
    assert "odszyfrowana" in bar and "Podpis poprawny" in bar and "Bob" in bar, bar

    # Detached-signed message.
    js("[...document.querySelectorAll('#msg-rows [data-id]')].find(r => !r.textContent.includes('zaszyfrowana')).click()")
    bar = wait("const b = document.querySelector('#reader-security'); return b && b.textContent.includes('Podpis') && b.textContent")
    print("signed bar:", bar)
    assert "Podpis poprawny" in bar
    assert "signature.asc" not in js("return document.querySelector('#reader-attachments').textContent")

    # Keys tab: two keys, then generate a third through the dialog.
    js("document.querySelector('[data-tab=keys]').click()")
    wait("return document.querySelectorAll('#keys-list tbody tr').length === 2")
    js("document.querySelector('#btn-key-generate').click()")
    wait("return document.querySelector('#sec-dialog select')")
    js("""const d = document.querySelector('#sec-dialog'); const ins = d.querySelectorAll('input');
          ins[0].value = 'Tester'; ins[1].value = 'tester@example.org';
          d.querySelector('select').value = 'ed25519';
          d.querySelectorAll('input[type=password]').forEach(p => p.value = 'tester-pass-1');
          d.querySelector('form').requestSubmit()""")
    wait("return document.querySelectorAll('#keys-list tbody tr').length === 3", 60)
    status = js("return document.querySelector('#keys-status').textContent")
    print("generated:", status)
    assert "tester@example.org" in status
    print("OK")
finally:
    if sid:
        req("DELETE", f"/session/{sid}")
