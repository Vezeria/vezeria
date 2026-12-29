# Motivi, grafici, testo misto e penna: esito dei 76 controlli

Provato su Linux con test automatici, sei motori SVG (Chrome, Firefox, WebKitGTK, resvg, librsvg, Inkscape), Ghostscript e il mouse.
Pressione e inclinazione vere (Windows) non sono state provate: i dati della penna qui sono simulati.

**OK**: 70, **NOTA**: 4, **NON PROVATO**: 1, **CORRETTO**: 1

| Punto | Esito | Note |
|---|---|---|
| 1 | OK | Cancellare a cavallo di due stili, scrivere al confine e lettere ripetute: decide la posizione del cursore. |
| 2 | OK | Provati tutti gli intervalli di "è à ù È € ® ™", emoji composte, giapponese, accenti separati. |
| 3 | OK | Stessa linea di base; l'altezza della riga segue la lettera più grande. |
| 4 | OK | Il solo colore non cambia la crenatura. Una legatura a cavallo di due stili si divide. |
| 5 | OK | Spazi doppi, a capo, righe vuote e tabulazioni. |
| 6 | OK | Testo semplice: prende lo stile al cursore. Copia o taglia interni: gli stili seguono le lettere. |
| 7 | OK | Il simbolo che manca arriva da un altro carattere. Le emoji fatte di immagini a colori non si disegnano. |
| 8 | NOTA | Misure diverse lungo la curva: corretto. Su curve più strette delle lettere, quelle grandi possono toccarsi, come in Illustrator. |
| 9 | OK | Riquadro largo mezzo punto: una parola per riga, nessun blocco. |
| 10 | OK | Svuotato e riscritto: resta lo stile di prima. |
| 11 | OK | Pieno, solo contorno, gradiente e opacità 40% nello stesso testo. |
| 12 | OK | Provato con un carattere variabile (Inter) a pesi diversi: nessun buco. |
| 13 | OK | Scene 82 e 83 nei sei motori. |
| 14 | OK | Gli stili tornano identici alla riapertura. |
| 15 | OK | Lastre separate con Ghostscript: metà nera solo sul Nero, metà spot solo sulla sua, foratura sul Ciano. |
| 16 | OK | Testo guidato dal foglio che si allunga, si accorcia, si svuota. |
| 17 | OK | Annulla e Ripristina durante la scrittura riportano insieme lettere e stili. |
| 18 | OK | Una versione cambia le parole, l'altra lo stile: l'unione tiene entrambi, sulle lettere giuste. |
| 19 | OK | Rampa 0-1-0: punte sottili ai due capi. |
| 20 | OK | Zero a metà tratto, NaN, 7 e -3: sempre fra 0 e 1. |
| 21 | OK | Il pennino gira per la via più corta: nessuno scatto fra 359° e 1°. |
| 22 | OK | Con il mouse larghezza piena, nessun dato superfluo. |
| 23 | OK | 720 campioni in 3 secondi: elaborati in meno di 0,3 s, pressione conservata entro il 6%. Simulato, non con una penna vera. |
| 24 | NON PROVATO | Gomma sul retro: scritta per Windows, manca la penna vera. |
| 25 | OK | Tutti e sette i pennelli. L'inclinazione gira il pennino calligrafico e allarga gli altri. |
| 26 | OK | Finestra ridotta a icona a metà pennellata: il tratto si chiude da solo. Provato con il mouse. |
| 27 | OK | Una pennellata è una sola voce di Annulla. |
| 28 | OK | Il profilo ha pochi nodi e si modifica con W; spostare i nodi non lo cambia. |
| 29 | OK | Riflettendo il tratto si riflette anche l'inclinazione. |
| 30 | CORRETTO | Nelle curve strette restavano forellini: il tratto ora si costruisce senza buchi. |
| 31 | OK | Scomposto ed esportato in PDF CMYK e tinta piatta. |
| 32 | OK | Otto pennellate intrecciate: 47 kB in tutto, dati per riaprirle compresi. |
| 33 | OK | Riaperto: profilo e inclinazione identici. |
| 34 | OK | Pieno su nero a 75, 100, 125, 150 e 400%, anche ruotato: nessuna riga nei sei motori. |
| 35 | OK | "Segue l'oggetto" acceso o spento. |
| 36 | OK | Mattonelle 0×0, scala 1e-9, NaN: nessun blocco. Se è invisibile si vede il tono medio. |
| 37 | OK | Ruotato di 37° con scostamenti negativi. |
| 38 | OK | Trasparente sopra un altro riempimento. |
| 39 | OK | Su contorno interno, centrato ed esterno. |
| 40 | OK | A dentro A e A-B-A si fermano. |
| 41 | OK | Gradiente libero, conico, testo e ombra che esce dalla mattonella. Con curve di diffusione e foto non provato. |
| 42 | OK | La modifica nella scheda del motivo si vede subito nel documento. |
| 43 | OK | Eliminato: resta il colore medio, con un avviso. |
| 44 | OK | ID diversi per ogni disegno. |
| 45 | OK | Lastre giuste. Aperto con Ghostscript e qpdf, non con Acrobat. |
| 46 | OK | Con piega, estrusione, trasparenza e ombra. La forma con foro non ha una scena sua. |
| 47 | OK | Fra due motivi diversi: dissolvenza dall'uno all'altro. |
| 48 | OK | Nomi con &, &lt;, >, virgolette e accenti. |
| 49 | OK | Riaperto resta un motivo modificabile. |
| 50 | OK | Tabella vuota, un valore, tutti zeri. |
| 51 | OK | Barre sotto lo zero corrette. La torta esclude i negativi e avvisa. |
| 52 | OK | 0,0001 e 1.000.000 insieme. |
| 53 | OK | NaN, inf, n/d, celle vuote, 12,5 e 12.5. |
| 54 | OK | Uno spicchio solo è un cerchio intero. |
| 55 | OK | 75% e 0,05%: aree esatte, etichetta fuori con la sua linea se serve. |
| 56 | OK | Un punto, buchi, 500 punti. |
| 57 | OK | 40 etichette lunghissime: inclinate, accorciate, sempre dentro il riquadro. |
| 58 | OK | Cambio di tipo: colori e titolo restano. |
| 59 | OK | SOMMA e moltiplicazioni: il grafico segue. |
| 60 | OK | Tinta piatta e contorno su una barra restano quando cambiano i numeri. |
| 61 | NOTA | Celle svuotate o intervallo sbagliato: avviso, e il grafico tiene gli ultimi dati. Il foglio è uno solo e le colonne non si rinominano. |
| 62 | OK | Scalato, ruotato, inclinato, con ombra diffusa: i dati continuano ad arrivare. |
| 63 | OK | Una copia legge le stesse celle. "Separa i dati" la rende indipendente. |
| 64 | OK | Etichette solo sulla lastra del Nero, spicchi in tinta piatta forati. |
| 65 | OK | Scene 84 e 85 nei sei motori. |
| 66 | OK | Ogni versione mostra i suoi numeri. |
| 67 | OK | Titolo del grafico con stili misti. |
| 68 | OK | Motivo su una serie di barre, in SVG. In PDF provati separatamente motivo e grafico. |
| 69 | OK | Pennellata a pressione come mattonella. |
| 70 | OK | Una parola a pois. |
| 71 | OK | Testo misto su una linea disegnata a mano. |
| 72 | NOTA | Nei bordi condivisi corretto. Nell'intreccio, dove i motivi sono trasparenti si vedono entrambi gli oggetti. |
| 73 | OK | Contorno esterno, ombra diffusa e piega sullo stesso testo. |
| 74 | NOTA | Layout automatico provato. I vincoli accettano gli angoli del grafico, ma senza una prova dedicata. |
| 75 | OK | Tutto in un documento: cinque lastre controllate a vista. |
| 76 | OK | Salvato, riaperto, modificato in tutte e quattro le funzioni, salvato ancora. |

## Pixel diversi, in percentuale

Dove il valore è alto si tratta di antialiasing su linee sottili (76) o di puntini più piccoli di un pixel (81).

```
                                     chrome   firefox    webkit     resvg      rsvg  inkscape
76_motivi                            1.47  *   1.48  *   2.23  *   1.21  *   1.18  *   0.66  *
77_motivo_pieno_senza_fessure        0.04      0.05      0.04      0.00      0.00      0.00
78_motivo_contorno                   0.01      0.01      0.04      0.00      0.01      0.00
79_motivo_effetti                    0.00      0.08      0.13      0.08      0.08      0.06
80_motivo_fusione_e_annidato         0.00      0.00      1.03  *   0.00      0.00      0.00
81_motivo_fitto_nativo               6.73  *   6.85  *  18.08  *   6.35  *   9.82  *   0.78  *
82_testo_misto                       0.12      0.12      0.58  *   0.00      0.07      0.06
83_testo_misto_effetti               0.06      0.07      0.57  *   0.00      0.02      0.03
84_grafici                           0.05      0.04      0.18      0.00      0.01      0.01
85_torta_intera_e_trasformata        0.02      0.02      0.07      0.00      0.00      0.00
86_penna                             0.13      0.15      1.07  *   0.00      0.00      0.00
87_incroci                           0.11      0.12      0.62  *   0.03      0.01      0.00
```
