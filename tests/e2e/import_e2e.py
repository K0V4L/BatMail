"""End-to-end smoke test of the real app (Linux): drives the built binary through tauri-driver.

Needs: webkit2gtk-driver, `cargo install tauri-driver --version ^2`, xvfb, and a build made with
`npx tauri build --debug --no-bundle`. Run: `xvfb-run -a tauri-driver &` then `python3 tests/e2e/import_e2e.py`.
It starts from a fresh app data dir and imports a small mbox twice (second run must add nothing).
"""
import json, time, urllib.request, os, sys, shutil

APP = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../target/debug/batmail"))
MBOX = "/tmp/batmail-e2e.mbox"
DATA = os.path.expanduser("~/.local/share/pl.k0v4l.batmail")
shutil.rmtree(DATA, ignore_errors=True)


def mail(i, ref, subj, body):
    r = f"In-Reply-To: <{ref}>\r\nReferences: <{ref}>\r\n" if ref else ""
    return (f"From karol@klient.pl Sat Dec 19 12:00:00 2026\nMessage-ID: <{i}>\r\nDate: Sat, 19 Dec 2026 12:00:00 +0000\r\n"
            f"From: Karol <karol@klient.pl>\r\nTo: jan.kowalski@firma.pl\r\n{r}Subject: {subj}\r\n\r\n{body}\r\n\n")


with open(MBOX, "w", encoding="utf-8") as f:
    f.write(mail("e2e1@klient.pl", None, "Zażółć gęślą", "Prośba o wycenę") + mail("e2e2@klient.pl", "e2e1@klient.pl", "Re: Zażółć gęślą", "Dziękuję") + "From x\n>From stary\n")

def req(method, path, body=None):
    r = urllib.request.Request("http://127.0.0.1:4444"+path, data=None if body is None else json.dumps(body).encode(), method=method, headers={"Content-Type":"application/json"})
    return json.loads(urllib.request.urlopen(r, timeout=60).read() or b"{}")
sid=None
try:
    sid = req("POST","/session",{"capabilities":{"alwaysMatch":{"tauri:options":{"application":APP}}}})["value"]["sessionId"]
    S=f"/session/{sid}"
    time.sleep(3)
    def find(css): return req("POST",S+"/element",{"using":"css selector","value":css})["value"]
    def text(css):
        el=list(find(css).values())[0]; return req("GET",S+f"/element/{el}/text")["value"]
    def count(css): return len(req("POST",S+"/elements",{"using":"css selector","value":css})["value"])
    n0 = count("#msg-rows [data-id]")
    print("rows at start:", n0)
    assert n0 == 4, "demo inbox"
    print("folders:", text("#folder-tree").replace("\n"," | "))
    el=list(find("#import-file").values())[0]
    req("POST",S+f"/element/{el}/value",{"text":MBOX})
    time.sleep(2)
    print("folders after:", text("#folder-tree").replace("\n"," | "))
    n = count("#msg-rows [data-id]")
    print("rows in Import:", n)
    assert n == 2, "both messages imported, the garbage block skipped"
    # second import is a no-op
    req("POST",S+f"/element/{el}/value",{"text":MBOX})
    time.sleep(2)
    print("rows in Import after 2nd import:", count("#msg-rows [data-id]"))
    assert count("#msg-rows [data-id]") == 2, "importing the same mbox again must not add messages"
    # Gmail tab: not connected on a fresh profile; connecting without a client id is refused by the core.
    tab=list(find('[data-tab=accounts]').values())[0]
    req("POST",S+f"/element/{tab}/click",{})
    time.sleep(1)
    print("gmail status:", text("#gm-status"))
    assert "Nie połączono" in text("#gm-status")
    btn=list(find("#gm-connect").values())[0]
    req("POST",S+f"/element/{btn}/click",{})
    time.sleep(2)
    print("connect without client id:", text("#gm-status"))
    assert "identyfikatora klienta" in text("#gm-status")
finally:
    if sid:
        try: req("DELETE",S)
        except Exception as e: print("delete err",e)
