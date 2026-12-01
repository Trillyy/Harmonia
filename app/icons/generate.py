"""Genera le icone di Harmonia (PNG, ICO, ICNS) in questa cartella: `python app/icons/generate.py app/icons`. Richiede Pillow."""
import sys
from PIL import Image, ImageDraw
out = sys.argv[1]
S = 2048
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(img)
m = int(S * 0.06)
d.rounded_rectangle([m, m, S - m, S - m], radius=int(S * 0.2), fill="#1c2027", outline="#2e3440", width=int(S*0.012))
def bez(p0, p1, p2, p3, n=400):
    for i in range(n + 1):
        t = i / n; u = 1 - t
        yield (u**3*p0[0]+3*u*u*t*p1[0]+3*u*t*t*p2[0]+t**3*p3[0],
               u**3*p0[1]+3*u*u*t*p1[1]+3*u*t*t*p2[1]+t**3*p3[1])
w = S * 0.065
top = (S*0.5, S*0.30)
lanes = [("#61afef", S*0.28), ("#98c379", S*0.72), ("#c678dd", S*0.5)]
bottom = S*0.74
for color, x in lanes:
    pts = list(bez((x, bottom), (x, S*0.52), (top[0], S*0.50), top)) if x != top[0] else [(x, bottom), top]
    if len(pts) == 2:
        pts = [(x, bottom + (top[1]-bottom)*i/400) for i in range(401)]
    for px, py in pts:
        d.ellipse([px-w/2, py-w/2, px+w/2, py+w/2], fill=color)
for color, x in lanes:
    r = S*0.075
    d.ellipse([x-r, bottom-r, x+r, bottom+r], fill="#1c2027", outline=color, width=int(w*0.75))
r = S*0.105
d.ellipse([top[0]-r, top[1]-r, top[0]+r, top[1]+r], fill="#4fa3ff")
r2 = S*0.045
d.ellipse([top[0]-r2, top[1]-r2, top[0]+r2, top[1]+r2], fill="#1c2027")
for size in (32, 64, 128, 256, 512, 1024):
    img.resize((size, size), Image.LANCZOS).save(f"{out}/{size}x{size}.png", optimize=True)
img.resize((256, 256), Image.LANCZOS).save(f"{out}/icon.ico", sizes=[(16,16),(24,24),(32,32),(48,48),(64,64),(128,128),(256,256)])
img.resize((1024, 1024), Image.LANCZOS).save(f"{out}/icon.icns")
print("ok")

# Immagini del setup NSIS (app/packaging/nsis), ricavate dall'icona.
import os
nsis = os.path.join(out, "..", "packaging", "nsis")
os.makedirs(nsis, exist_ok=True)
side = Image.new("RGB", (164, 314), "#16191f")
ic = img.resize((112, 112), Image.LANCZOS)
side.paste(ic, (26, 60), ic)
ImageDraw.Draw(side).rectangle([0, 0, 3, 314], fill="#4fa3ff")
side.save(os.path.join(nsis, "sidebar.bmp"))
head = Image.new("RGB", (150, 57), "#ffffff")
h = img.resize((44, 44), Image.LANCZOS)
head.paste(h, (100, 6), h)
head.save(os.path.join(nsis, "header.bmp"))
