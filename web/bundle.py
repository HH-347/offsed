#!/usr/bin/env python3
"""Bundle the offsed web app into one self-contained HTML file.

Usage: python3 web/bundle.py [out.html]
Needs web/pkg/ from wasm-bindgen (see .github/workflows/web.yml).
The result works when opened straight from disk (file://), on GitHub Pages
and inside Claude, because the WebAssembly, the script and the sample files
are all inlined.
"""
import base64, json, pathlib, sys

web = pathlib.Path(__file__).resolve().parent
root = web.parent
out = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else root / "dist" / "index.html"

page = (web / "index.html").read_text(encoding="utf-8")
glue = (web / "pkg" / "offsed_web.js").read_text(encoding="utf-8")
app = (web / "app.js").read_text(encoding="utf-8")
wasm = base64.b64encode((web / "pkg" / "offsed_web_bg.wasm").read_bytes()).decode()
samples = {
    name: base64.b64encode((root / "examples" / name).read_bytes()).decode()
    for name in ["invitation.docx", "deck.pptx", "budget.xlsx", "guests.csv"]
}

for label, code in [("glue", glue), ("app", app)]:
    assert "</script" not in code.lower(), f"{label} contains </script"

for marker in ["/*__GLUE__*/", "/*__WASM__*/", "/*__SAMPLES__*/", "/*__APP__*/"]:
    assert page.count(marker) == 1, marker

page = (
    page.replace("/*__GLUE__*/", glue)
    .replace("/*__WASM__*/", wasm)
    .replace("/*__SAMPLES__*/", json.dumps(samples))
    .replace("/*__APP__*/", app)
)
out.parent.mkdir(parents=True, exist_ok=True)
out.write_text(page, encoding="utf-8")
print(f"wrote {out} ({out.stat().st_size / 1e6:.2f} MB)")
