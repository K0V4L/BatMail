"""Security audit 2026-12-22: a link in a received message must never take over the app window.

Real app on Linux (same setup as import_e2e.py: `npx tauri build --debug --no-bundle`, then
`xvfb-run -a tauri-driver &`, then `python3 tests/e2e/audit_navigation_e2e.py`).

The message's HTML is shown in a sandboxed frame; a clicked link asks to navigate the whole
window and the Rust side decides. Before the fix, addresses on the app's own *.localhost names
(`http://tauri.localhost/`, `http://ipc.localhost/`) were treated as the app itself and the window
navigated away from StormBox (blank or foreign page until restart). After the fix the window stays
on StormBox and such a link only goes to the browser like any other web link.
"""
import json, time, urllib.request, os, shutil

APP = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../target/debug/batmail"))
EML = "/tmp/batmail-audit-link.eml"
DATA = os.path.expanduser("~/.local/share/pl.k0v4l.batmail")
shutil.rmtree(DATA, ignore_errors=True)

with open(EML, "w", encoding="utf-8") as f:
    f.write(
        "Message-ID: <audit-link@attacker.example>\r\nDate: Tue, 22 Dec 2026 12:00:00 +0000\r\n"
        "From: Faktury <faktury@attacker.example>\r\nTo: jan.kowalski@firma.pl\r\n"
        "Subject: Audyt: link do faktury\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n"
        "<p>Faktura w załączniku:</p><p><a id=\"evil\" href=\"http://tauri.localhost/\">Pobierz fakturę</a></p>\r\n"
    )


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

    def wait(script, timeout=10):
        end = time.time() + timeout
        while time.time() < end:
            v = js(script)
            if v:
                return v
            time.sleep(0.3)
        raise AssertionError("timeout: " + script)

    el = req("POST", S + "/element", {"using": "css selector", "value": "#import-file"})["value"]
    req("POST", S + f"/element/{list(el.values())[0]}/value", {"text": EML})
    wait("return [...document.querySelectorAll('#msg-rows [data-id]')].some(r => r.textContent.includes('Audyt: link'))")
    js("[...document.querySelectorAll('#msg-rows [data-id]')].find(r => r.textContent.includes('Audyt: link')).click()")
    wait("return !!document.querySelector('#reader-html iframe')?.contentDocument?.querySelector('#evil')")
    start = js("return location.href")
    print("app at:", start)

    frame = req("POST", S + "/element", {"using": "css selector", "value": "#reader-html iframe"})["value"]
    req("POST", S + "/frame", {"id": frame})
    link = req("POST", S + "/element", {"using": "css selector", "value": "#evil"})["value"]
    print("link:", req("GET", S + f"/element/{list(link.values())[0]}/attribute/href")["value"],
          "target:", req("GET", S + f"/element/{list(link.values())[0]}/attribute/target")["value"])
    req("POST", S + f"/element/{list(link.values())[0]}/click", {})
    req("POST", S + "/frame/parent", {})
    time.sleep(3)

    after = js("return location.href")
    still_app = js("return !!document.querySelector('#msg-rows')")
    print("after click:", after, "| StormBox still shown:", still_app)
    assert still_app and after == start, f"EXPLOIT: the message link took over the app window ({after})"
    print("OK: the window stayed on StormBox")
finally:
    if sid:
        try:
            req("DELETE", f"/session/{sid}")
        except Exception:
            pass
