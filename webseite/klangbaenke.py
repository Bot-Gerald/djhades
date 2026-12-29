# Kleine Fassung einer Klangbank fuer die Webseite. Nur Standardbibliothek (Python ab 3.12 wegen math.sumprod).
#   python -I webseite/klangbaenke.py QUELLE ZIEL [bank ...]   baut ZIEL/<bank>/bank.json, klang.wav, LIZENZ.txt und ZIEL/<bank>.bank
#   python -I webseite/klangbaenke.py QUELLE - [bank ...]      rechnet nur die Bytes aus bank.json vor
# QUELLE ist der Ordner `klangbaenke` des Programms. `<bank>.bank` ist, was die Seite laedt: vier Byte Laenge, dann bank.json, dann die
# Toene als Differenzen, erst alle hohen, dann alle niedrigen Bytes, mit zlib gepackt.
import array, hashlib, json, math, os, shutil, struct, sys, wave, zlib

STILLE, SCHUTZ, TAPS = 64, 128, 96          # STILLE und SCHUTZ wie in engine/src/audio/klangbank/bank.rs, in Frames der NEUEN Rate
# rate, kanaele, Ebenen (alte Nummern), Artikulationen: name -> (Zahl der Noten, Sekunden): bei Schleifen Sekunden der
# Schleife, sonst Laenge des Tons. vor: Sekunden vor dem Einsatz, halt: vom Einsatz bis zum Schleifenanfang.
PLAN = {
 'chor-frei':  dict(rate=24000, kan=1, e=[1], vor=.13, halt=.25, a=dict(ah=(5,1.0), oh=(5,1.0), oo=(5,1.0), ee=(5,1.0), eh=(5,1.0))),
 'geige':      dict(rate=32000, kan=1, e=[1], vor=.06, halt=.35, a=dict(gehalten=(8,1.2), tremolo=(5,1.0), spiccato=(6,.45), pizzicato=(6,.7))),
 'streicher':  dict(rate=24000, kan=2, e=[1], vor=.12, halt=.35, a=dict(gehalten=(8,1.2), tremolo=(5,1.0), spiccato=(7,.5), pizzicato=(7,.7))),
 'trompete':   dict(rate=32000, kan=1, e=[1], vor=.03, halt=.30, a=dict(gehalten=(6,1.0), vibrato=(6,1.0), staccato=(6,.5), gedaempft=(5,1.0), nacht=(5,1.0))),
 'blech':      dict(rate=32000, kan=1, e=[1], vor=.08, halt=.30, a=dict(gehalten=(7,1.0), staccato=(7,.5))),
 'gitarre':    dict(rate=32000, kan=1, e=[1], vor=.01, halt=0,   a=dict(offen=(9,2.6), hand=(7,.30), kurz=(8,.55), tot=(5,.21), loslassen=(8,.30))),
 'schlagwerk': dict(rate=32000, kan=1, e=[2], vor=.02, halt=0,   a=dict(satz=(68,.7))),
 'klavier':    dict(rate=32000, kan=1, e=[2], vor=.01, halt=0,   a=dict(klang=(11,2.8), loslassen=(8,.5))),
 'orgel':      dict(rate=24000, kan=2, e=[1], vor=.12, halt=.45, a=dict(klang=(9,1.6), ausklang=(6,1.0))),
}
LANG = {58: 3.0, 59: 2.5, 99: 2.5, 100: 2.5, 93: 1.6, 97: 1.6, 98: 1.4, 49: 1.4, 101: 1.4, 83: 1.0}   # Schlaege, die ausklingen muessen

MITTE = []                                   # Anhebung je Mono-Zone in dB, zum Nachsehen

def waehle(j, p):
    """Die Zonen der Web-Fassung: je Reihe n gleichmaessig verteilte Noten der Wechselprobe 0, lueckenlos von 0 bis 127."""
    aus = []
    for g in range(len(j['gruppen'])):
        for an, (name, (n, sek)) in enumerate(p['a'].items()):
            alt = j['artikulationen'].index(name)
            for en, ea in enumerate(p['e']):
                r = sorted((z for z in j['zonen'] if (z['g'], z['a'], z['e'], z['w']) == (g, alt, ea, 0)), key=lambda z: z['note'])
                m = min(n, len(r))
                r = [r[round(i * (len(r) - 1) / max(1, m - 1))] for i in range(m)]
                fest = j['kennung'] == 'schlagwerk'
                for i, z in enumerate(r):
                    von = 0 if i == 0 else (r[i-1]['note'] + z['note']) // 2 + 1
                    bis = 127 if i == m - 1 else (z['note'] + r[i+1]['note']) // 2
                    if fest: von, bis = z['von'], z['bis']            # jede Note ist ein eigenes Instrument
                    s = LANG.get(z['note'], sek) if fest else sek
                    aus.append(dict(z, g=g, a=an, e=en, w=0, von=von, bis=bis, _sek=s))
    return aus

def frames_von(z, p, fq):
    """Laenge der Zone in Frames der neuen Rate (ohne STILLE) nach Plan; genau erst beim Bauen."""
    vor = min(p['vor'], (z['einsatz'] - z['start']) / fq)
    if z['schleifeB']:
        return round((vor + min(p['halt'] + z['_sek'], (z['schleifeB'] - z['einsatz']) / fq)) * p['rate']) + SCHUTZ
    return round(min(vor + z['_sek'], (z['ende'] - z['start']) / fq) * p['rate'])

def kerne(zaehler, nenner):
    """Fenster-Sinc je Phase fuer den Schritt fq/fz = zaehler/nenner; Grenze 0,46 der neuen Rate."""
    g = 0.46 * nenner / zaehler
    i0 = lambda x: sum((x / 2) ** (2 * k) / math.factorial(k) ** 2 for k in range(25))
    aus = []
    for ph in range(nenner):
        b = ph / nenner; h = []
        for i in range(TAPS):
            x = i - (TAPS / 2 - 1) - b; y = 2 * g * x
            h.append((math.sin(math.pi * y) / (math.pi * y) if abs(y) > 1e-9 else 1.) * i0(8.5 * math.sqrt(max(0., 1 - (x / (TAPS / 2)) ** 2))))
        s = sum(h); aus.append([c / s for c in h])
    return aus

def hole(f, kopf, j, ab, bis, kan):
    """Quellframes ab..bis als Kanallisten; mono ist die Mitte, auf die Leistung beider Kanaele angehoben (hoechstens 3 dB)."""
    k = j['kanaele']; f.seek(kopf + ab * k * 2)
    x = array.array('h'); x.frombytes(f.read((bis - ab) * k * 2))
    if k == 1: return [list(map(float, x))]
    l, r = x[0::2], x[1::2]
    l, r = list(map(float, l)), list(map(float, r))
    if kan == 2: return [l, r]
    m = [(a + b) * .5 for a, b in zip(l, r)]
    g = math.sqrt((math.sumprod(l, l) + math.sumprod(r, r)) / 2 / (math.sumprod(m, m) or 1.))
    g = min(g, 2 ** .5, 32000 / max(1., max(map(abs, m)))); MITTE.append(20 * math.log10(max(g, 1e-6)))
    return [[v * g for v in m]]

def taste_um(x, n, za, ne, ker):
    x = [0.] * (TAPS // 2) + x + [0.] * TAPS; aus = []
    for i in range(n):
        q, ph = divmod(i * za, ne); o = q + 1            # x[o + TAPS/2 - 1] ist Quellframe q
        w = x[o:o + TAPS]
        if len(w) < TAPS: w = w + [0.] * (TAPS - len(w))
        aus.append(math.sumprod(w, ker[ph]))
    return aus

def baue_zone(f, kopf, j, z, p, za, ne, ker):
    fq, rz = j['rate'], p['rate']
    ab = max(z['start'], z['einsatz'] - round(p['vor'] * fq)); ab -= (ab - z['start']) % za
    ab = max(ab, z['start'])
    bis = z['schleifeB'] or z['ende']
    ein = round((z['einsatz'] - ab) * ne / za)
    if z['schleifeB']:
        lang = min(bis, z['einsatz'] + round((p['halt'] + z['_sek'] + .06) * fq))
    else:
        lang = min(bis, ab + round((p['vor'] + z['_sek']) * fq))
    ys = [taste_um(x, (lang - ab) * ne // za, za, ne, ker) for x in hole(f, kopf, j, ab, lang, p['kan'])]
    n = len(ys[0])
    if ab > z['start']:                                                   # vorn gekuerzt: zehn Millisekunden einblenden
        for y in ys:
            for i in range(min(rz // 100, max(1, ein))): y[i] *= math.sin(math.pi / 2 * i / (rz // 100)) ** 2
    if not z['schleifeB']:
        weg = max(SCHUTZ, int(n * (.35 if lang < bis else .02)))          # gekuerzt: langes Ausblenden
        for y in ys:
            for i in range(weg): y[n - weg + i] *= math.cos(math.pi / 2 * (i + 1) / weg) ** 2
        return ys, ein, 0, 0, None
    X = round(.05 * rz); A = max(ein + X + 1, ein + round(p['halt'] * rz)); such = round(.06 * rz)
    m = [sum(t) for t in zip(*ys)]
    ref = m[A - X:A]; er = math.sumprod(ref, ref) or 1.; best = (-2., n)
    for B in range(max(A + X + 1, n - 2 * such), n + 1):                  # Naht mit der groessten Aehnlichkeit
        w = m[B - X:B]; c = math.sumprod(w, ref) / math.sqrt(er * (math.sumprod(w, w) or 1.))
        if c > best[0]: best = (c, B)
    r, B = best; r = max(0., r)
    for k, y in enumerate(ys):
        alt = y[A - X:A]
        for i in range(X):
            t = math.pi / 2 * (i + 1) / X; s, c = math.sin(t), math.cos(t); nn = math.sqrt(1 + 2 * r * s * c)
            y[B - X + i] = (y[B - X + i] * c + alt[i] * s) / nn           # leistungsgleich
        ys[k] = y[:B] + y[A:A + SCHUTZ]                                   # 128 Schutzframes ab A
    return ys, ein, A, B, best[0]

def baue(quelle, ziel, name, nur=None):
    p = PLAN[name]; j = json.load(open(f'{quelle}/{name}/bank.json', encoding='utf-8'))
    zonen = waehle(j, p)[:nur]
    if ziel == '-':
        A = len(p['a']); los = j.get('loslassen', {}).get('artikulation', 'loslassen')
        for r in {(g, a, e) for g in range(len(j['gruppen'])) for a in range(A) for e in range(len(p['e'])) if list(p['a'])[a] != los}:
            alle = sorted(t for z in zonen if (z['g'], z['a'], z['e']) == r for t in range(z['von'], z['bis'] + 1))
            assert alle == list(range(128)), (name, r)
        fr = sum(frames_von(z, p, j['rate']) + STILLE for z in zonen) + STILLE
        return len(zonen), fr, fr * p['kan'] * 2
    f = open(f'{quelle}/{name}/klang.wav', 'rb'); k = f.read(44)
    assert k[:4] == b'RIFF' and k[36:40] == b'data' and struct.unpack('<HHI', k[20:28]) == (1, j['kanaele'], j['rate'])
    t = math.gcd(j['rate'], p['rate']); za, ne = j['rate'] // t, p['rate'] // t; ker = kerne(za, ne)
    pcm = array.array('h', bytes(STILLE * 2 * p['kan'])); neu = []; naht = []
    for z in zonen:
        ys, ein, A, B, r = baue_zone(f, 44, j, z, p, za, ne, ker)
        start = len(pcm) // p['kan']; n = len(ys[0])
        for i in range(n):
            for y in ys: pcm.append(max(-32768, min(32767, round(y[i]))))
        pcm.extend([0] * STILLE * p['kan'])
        e = {k: z[k] for k in ('g', 'a', 'e', 'w', 'note', 'von', 'bis')}
        e.update(start=start, einsatz=start + ein, schleifeA=start + A if B else 0, schleifeB=start + B if B else 0,
                 ende=start + n, pegelDb=z['pegelDb'])
        if 'cent' in z: e['cent'] = z['cent']
        neu.append(e); naht.append(r)
    roh = pcm.tobytes(); fr = len(pcm) // p['kan']; z = f'{ziel}/{name}'; os.makedirs(z, exist_ok=True)
    with wave.open(f'{z}/klang.wav', 'wb') as w: w.setparams((p['kan'], 2, p['rate'], 0, 'NONE', '')); w.writeframes(roh)
    k = {x: v for x, v in j.items() if x not in ('zonen', 'wechselJe', 'schlaege')}
    k.update(rate=p['rate'], kanaele=p['kan'], frames=fr, wechsel=1, artikulationen=list(p['a']), ebenen=[j['ebenen'][i] for i in p['e']],
             sha256=hashlib.sha256(open(f'{z}/klang.wav', 'rb').read()).hexdigest(), zonen=neu)
    json.dump(k, open(f'{z}/bank.json', 'w', encoding='utf-8'), ensure_ascii=False, separators=(',', ':'))
    shutil.copy(f'{quelle}/{name}/LIZENZ.txt', z)
    pruefe(k, len(roh), nur)
    kb = json.dumps(k, ensure_ascii=False, separators=(',', ':')).encode(); kb += b' ' * (-len(kb) % 4)
    d = array.array('H', bytes(len(roh)))
    for c in range(p['kan']):
        s = pcm[c::p['kan']]; d[c::p['kan']] = array.array('H', [(a - b) & 0xffff for a, b in zip(s, [0] + s[:-1].tolist())])
    b = d.tobytes(); packung = zlib.compress(b[1::2] + b[0::2], 9)
    open(f'{ziel}/{name}.bank', 'wb').write(struct.pack('<I', len(kb)) + kb + packung)
    print(f'{name}: {len(roh) / 1e6:.2f} MB Toene, {(len(packung) + len(kb)) / 1e6:.2f} MB gepackt')
    return len(neu), fr, len(roh), naht

def pruefe(j, byte, nur=None):
    """Dieselben Regeln wie Klangbank::aus (bank.rs:116-274)."""
    assert byte == j['frames'] * j['kanaele'] * 2 and 8000 <= j['rate'] <= 192000
    A, E = len(j['artikulationen']), len(j['ebenen']); tafel = set()
    for z in j['zonen']:
        s, e, a, b, n = (z[k] for k in ('start', 'einsatz', 'schleifeA', 'schleifeB', 'ende'))
        assert STILLE <= s <= e < n <= j['frames'] and (a == b == 0 or (e < a < b and b + SCHUTZ <= n)), z
        for t in range(z['von'], z['bis'] + 1):
            assert (z['g'], z['a'], z['e'], t) not in tafel, ('Ueberlappung', z); tafel.add((z['g'], z['a'], z['e'], t))
    los = j.get('loslassen', {}).get('artikulation', 'loslassen')
    if nur is None:
        fehlt = [(g, a, e, t) for g in range(len(j['gruppen'])) for a in range(A) if j['artikulationen'][a] != los for e in range(E) for t in range(128) if (g, a, e, t) not in tafel]
        assert not fehlt, fehlt[:3]

if __name__ == '__main__':
    q, ziel = sys.argv[1:3]; nur = int(os.environ['NUR']) if 'NUR' in os.environ else None; ges = 0
    for name in sys.argv[3:] or PLAN:
        r = baue(q, ziel, name, nur); ges += r[2]
        print(f"{name:11} Zonen {r[0]:3}  Frames {r[1]:8}  Byte {r[2]:9} = {r[2]/1e6:.2f} MB", 'Naht', [None if x is None else round(x, 2) for x in r[3]] if len(r) > 3 else '')
    if MITTE: print('Mitte angehoben um dB', round(min(MITTE), 1), 'bis', round(max(MITTE), 1))
    print('zusammen', round(ges / 1e6, 2), 'MB')
