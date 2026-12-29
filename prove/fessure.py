#!/usr/bin/env python3
"""Cerca righe sottili fra forme vicine: stesso SVG su nero e su bianco, a vari ingrandimenti.
  python3 prove/fessure.py /tmp/prove [chrome firefox webkit]"""
import sys, os, numpy as np
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import confronta as C
from PIL import Image
d = os.path.abspath(sys.argv[1]); nomi = sys.argv[2:] or ['chrome', 'firefox', 'webkit']
def dentro(z):
    """pixel che cambiano col fondo ma hanno da due lati opposti pixel che non cambiano"""
    f = z <= 3; r = np.zeros_like(f)
    for ax in (0, 1): r |= np.roll(f, 2, ax) & np.roll(f, -2, ax)
    r[:4] = r[-4:] = False; r[:, :4] = r[:, -4:] = False
    return np.where(r, z, 0)
for f in ('37_bordi_condivisi_bianco', '64_ricalco', '57_gomma_coltello'):
    s = open(f'{d}/{f}.svg', encoding='utf-8').read(); s = s.replace('<rect width="200" height="200" fill="#000000"/>', '')
    for k in ('black', 'white'): open(f'{d}/_{k}.svg', 'w', encoding='utf-8').write(s.replace('</defs>\n', f'</defs>\n<rect x="-9" y="-9" width="999" height="999" fill="{k}"/>', 1))
    for n in nomi:
        m = C.Web(n); o = []
        for z in (0.75, 1, 1.25, 1.33, 3):
            w = round(200 * z); a, b = (C.su_bianco(m.scatta(f'{d}/_{k}.svg', w, w, 'img')) for k in ('black', 'white'))
            v = dentro(np.abs(a - b).max(2)); o.append(f'{z:g}x: {int((v > 12).sum()):4d} px, max {v.max():3d}')
        m.fine(); print(f'{f:28}{n:9}' + ' | '.join(o), flush=True)
