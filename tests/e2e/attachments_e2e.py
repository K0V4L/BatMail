"""End-to-end test of received attachments in the real app (Linux, same setup as import_e2e.py).

Starts from a fresh data dir (demo mailbox), opens the demo invoice, checks the attachment bar,
the HTML preview (scripts and remote images blocked), the text and image previews, and deleting
the local copy of an attachment from the context menu.
"""
import json, time, urllib.request, os, shutil

APP = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../target/debug/batmail"))
DATA = os.path.expanduser("~/.local/share/pl.k0v4l.batmail")
shutil.rmtree(DATA, ignore_errors=True)


def req(method, path, body=None):
    r = urllib.request.Request("http://127.0.0.1:4444" + path, data=None if body is None else json.dumps(body).encode(),
                               method=method, headers={"Content-Type": "application/json"})
    return json.loads(urllib.request.urlopen(r, timeout=60).read() or b"{}")


sid = None
try:
    sid = req("POST", "/session", {"capabilities": {"alwaysMatch": {"tauri:options": {"application": APP}}}})["value"]["sessionId"]
    S = f"/session/{sid}"
    time.sleep(3)

    def js(script, *args):
        return req("POST", S + "/execute/sync", {"script": script, "args": list(args)})["value"]

    def js_async(script):
        return req("POST", S + "/execute/async", {"script": script, "args": []})["value"]

    js("[...document.querySelectorAll('#msg-rows [data-id]')].find(r => r.textContent.includes('Faktura VAT')).click()")
    time.sleep(1.5)
    chips = js("return [...document.querySelectorAll('[data-att-id]')].map(c => c.querySelector('.att-name').textContent)")
    print("attachments:", chips)
    assert chips == ["Faktura_12_2026.html", "uwagi.txt", "logo.png"], chips

    js("document.querySelector('[data-att-id]').click()")
    time.sleep(1.5)
    frame = js("const f = document.querySelector('#viewer-content iframe'); return f && {sandbox: f.getAttribute('sandbox'), doc: f.srcdoc.slice(0, 200)}")
    print("html preview:", frame)
    assert frame and frame["sandbox"] == "" and "default-src 'none'" in frame["doc"]
    assert js("return !document.querySelector('#reader-main').classList.contains('hidden')") is False
    print("note:", js("return document.querySelector('#viewer-note').textContent"))

    chip_ids = js("return [...document.querySelectorAll('[data-att-id]')].map(c => c.dataset.attId)")
    js(f"document.querySelector('[data-att-id=\"{chip_ids[1]}\"]').click()")
    time.sleep(1)
    txt = js("return document.querySelector('#viewer-content pre')?.textContent")
    print("text preview:", repr(txt))
    assert txt and "płatność przelewem" in txt

    js(f"document.querySelector('[data-att-id=\"{chip_ids[2]}\"]').click()")
    time.sleep(1)
    size = js_async("const done = arguments[0]; const img = document.querySelector('#viewer-content img');"
                    "if (!img) return done(null); const r = () => done([img.naturalWidth, img.naturalHeight]);"
                    "img.complete ? r() : (img.onload = r, img.onerror = () => done('error'));")
    print("image preview:", size)
    assert size == [16, 16], size

    # Context menu -> delete the text file's local copy (confirm() is answered yes).
    js("window.confirm = () => true")
    js(f"document.querySelector('[data-att-id=\"{chip_ids[1]}\"]').dispatchEvent(new MouseEvent('contextmenu', {{bubbles: true, clientX: 700, clientY: 260}}))")
    time.sleep(0.5)
    entries = js("return [...document.querySelectorAll('.context-pop .menu-entry')].map(b => b.firstChild.textContent)")
    print("menu:", entries)
    assert "Usuń załącznik" in entries and "Zapisz wszystkie…" in entries
    js("[...document.querySelectorAll('.context-pop .menu-entry')].find(b => b.textContent.includes('Usuń załącznik')).click()")
    time.sleep(1.5)
    state = js(f"const c = document.querySelector('[data-att-id=\"{chip_ids[1]}\"]'); return [c.classList.contains('unavailable'), c.querySelector('.att-size').textContent]")
    print("after delete:", state)
    assert state == [True, "usunięty lokalnie"], state
    print("OK")
finally:
    if sid:
        req("DELETE", f"/session/{sid}")
