#!/usr/bin/env python3
"""Apre gli SVG di prova in piu programmi e li confronta con il disegno di Vezeria.

  VEZERIA_PROVE=/tmp/prove cargo test svg_cases
  python3 prove/confronta.py /tmp/prove [chrome firefox webkit resvg rsvg inkscape] [--solo 19] [--modo img|inline|scheda]

Serve: pip install pillow numpy selenium. I programmi non trovati vengono saltati.
Un pixel e sbagliato solo se nessun pixel vicino (entro 1 px a scala 2) ha un colore simile.
"""
import sys, os, glob, shutil, subprocess, io, base64
import numpy as np
from PIL import Image

def su_bianco(im):
    im = im.convert('RGBA'); b = Image.new('RGBA', im.size, 'white'); b.alpha_composite(im); return np.asarray(b.convert('RGB')).astype(int)

def confronta(a, b, soglia=28):
    h, w = min(a.shape[0], b.shape[0]), min(a.shape[1], b.shape[1]); a, b = a[:h, :w], b[:h, :w]
    def lato(p, q):
        best = np.full((h, w), 999); pad = np.pad(q, ((1, 1), (1, 1), (0, 0)), 'edge')
        for y in range(3):
            for x in range(3): best = np.minimum(best, np.abs(p - pad[y:y + h, x:x + w]).max(2))
        return best
    m = np.maximum(lato(a, b), lato(b, a)) > soglia
    return 100 * m.mean(), m

def pagina(svg, w, h, modo):
    if modo == 'inline':
        s = open(svg, encoding='utf-8').read(); s = s[s.index('<svg'):]
        corpo = f'<div id=a style="width:{w}px;height:{h}px">{s}</div><style>#a svg{{width:{w}px;height:{h}px;display:block}}</style>'
    else: corpo = f'<img src="file://{svg}" style="width:{w}px;height:{h}px;display:block">'
    p = svg + '.html'
    open(p, 'w', encoding='utf-8').write(f'<!DOCTYPE html><meta charset=utf-8><style>body{{margin:0;background:#fff}}</style>{corpo}'); return p

class Web:
    def __init__(s, nome):
        from selenium import webdriver
        s.nome = nome
        if nome == 'chrome':
            o = webdriver.ChromeOptions(); [o.add_argument(x) for x in ('--headless=new', '--no-sandbox', '--allow-file-access-from-files', '--force-color-profile=srgb', '--hide-scrollbars')]
            o.binary_location = os.environ.get('CHROME', shutil.which('google-chrome') or shutil.which('chromium') or '')
            s.d = webdriver.Chrome(options=o, service=webdriver.ChromeService(os.environ.get('CHROMEDRIVER')))
        elif nome == 'firefox':
            o = webdriver.FirefoxOptions(); o.add_argument('-headless'); o.binary_location = os.environ.get('FIREFOX', shutil.which('firefox') or '')
            s.d = webdriver.Firefox(options=o, service=webdriver.FirefoxService(os.environ.get('GECKODRIVER', shutil.which('geckodriver'))))
        else:
            from selenium.webdriver import WebKitGTK, WebKitGTKOptions
            from selenium.webdriver.webkitgtk.service import Service
            o = WebKitGTKOptions(); o.binary_location = glob.glob('/usr/lib/*/webkit2gtk-4.1/MiniBrowser')[0]; o.add_argument('--automation')
            s.d = WebKitGTK(options=o, service=Service(shutil.which('WebKitWebDriver')))
        s.d.set_window_size(1400, 1000)
    def scatta(s, svg, w, h, modo):
        s.d.set_window_size(max(w, 1200) + 40, max(h, 900) + 200)
        s.d.get('file://' + (svg if modo == 'scheda' else pagina(svg, w, h, modo)))
        import time; time.sleep(0.5 if s.nome == "webkit" else 0.12)  # WebKit decodifica le immagini in ritardo
        return Image.open(io.BytesIO(base64.b64decode(s.d.get_screenshot_as_base64()))).crop((0, 0, w, h))
    def fine(s): s.d.quit()

class Comando:
    def __init__(s, nome): s.nome = nome
    def scatta(s, svg, w, h, modo):
        o = f'{svg}.{s.nome}.tmp.png'
        c = {'resvg': [os.environ.get('RESVG', 'resvg'), '-w', str(w), '-h', str(h), svg, o], 'rsvg': ['rsvg-convert', '-w', str(w), '-h', str(h), '-o', o, svg],
             'inkscape': ['inkscape', svg, '-w', str(w), '-h', str(h), '-o', o]}[s.nome]
        r = subprocess.run(c, capture_output=True, text=True)
        if not os.path.exists(o): raise RuntimeError(r.stderr[-300:])
        im = Image.open(o); im.load(); os.remove(o); return im
    def fine(s): pass

def main():
    a = sys.argv[1:]; dir = os.path.abspath(a.pop(0)); solo = modo = None
    if '--solo' in a: i = a.index('--solo'); solo = a[i + 1]; del a[i:i + 2]
    if '--modo' in a: i = a.index('--modo'); modo = a[i + 1]; del a[i:i + 2]
    modo = modo or 'img'; tot = {}
    casi = [f for f in sorted(glob.glob(dir + '/*.svg')) if not solo or os.path.basename(f).startswith(solo)]
    motori = []
    for n in a or ['chrome', 'firefox', 'webkit', 'resvg', 'rsvg', 'inkscape']:
        try: motori.append(Web(n) if n in ('chrome', 'firefox', 'webkit') else Comando(n))
        except Exception as e: print(f'{n}: non disponibile ({str(e)[:160]})')
    print(f'{"":34}' + ''.join(f'{m.nome:>10}' for m in motori), flush=True)
    for f in casi:
        rif = Image.open(f[:-4] + '.rif.png'); w, h = rif.size
        if modo == 'scheda': w, h = w // 2, h // 2; rif = rif.resize((w, h), Image.BOX)
        r = su_bianco(rif); riga = []
        for m in motori:
            try:
                im = m.scatta(f, w, h, modo); p, k = confronta(r, su_bianco(im))
                im.convert('RGB').save(f'{f[:-4]}.{m.nome}.{modo}.png'); riga.append(p)
            except Exception as e: riga.append(-1); print(m.nome, str(e)[:200].replace('\n', ' '))
        print(f'{os.path.basename(f)[:-4]:34}' + ''.join(f'{"ERRORE" if p < 0 else f"{p:.2f}" + ("  *" if p > 0.3 else "   "):>10}' for p in riga), flush=True)
    [m.fine() for m in motori]
if __name__ == '__main__': main()
