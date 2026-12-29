# Esportazione SVG: esito degli 82 controlli

Programmi usati: Chrome 159, Firefox 162, WebKitGTK 2.52, resvg 0.51, librsvg 2.58, Inkscape 1.2, su Linux.

**OK**: 50, **NOTA**: 3, **CORRETTO**: 27, **ASSENTE**: 1, **NON PROVATO**: 1

| Punto | Esito | Note |
|---|---|---|
| 01 blu RGB in documento CMYK | OK | Il colore RGB resta quello. La prova di stampa è una vista a parte e non entra nell'SVG. |
| 02 tinta piatta 100% e 35% | OK | Identica. |
| 03 nero puro e nero ricco | OK | Due neri diversi, come in Vezeria (#141414 e #080909 senza profilo). |
| 04 sovrastampa | NOTA | Per scelta l'SVG mostra quello che mostra la vista normale: la sovrastampa si vede solo nella prova di stampa e nel PDF. |
| 05 profilo ICC | OK | Provato con FOGRA39: SVG e PNG usano lo stesso colore convertito. |
| 06 rosso-verde, blu-giallo | OK | Identico: entrambi interpolano in sRGB. Il centro è quindi scuro in tutti e due, non giallo brillante. |
| 07 sfumature trasparenti | OK | Nessun alone diverso da Vezeria. |
| 08 alfa 0,004 e opacità 0 | OK | Corretti. |
| 09 conico al 400% | CORRETTO | Era un'immagine: ora è un ventaglio vettoriale, nitido a ogni zoom. |
| 10 conico su forme e lettere | CORRETTO | Come sopra, anche su contorni e testo ruotato. |
| 11 punti liberi a zoom alto | NOTA | Resta un'immagine: la sfumatura è morbida e il bordo della forma è vettoriale. |
| 12 diffusione con angoli tondi | OK | Nessun rettangolo o bordo chiaro. |
| 13 diffusione ruotata, fuori tavola | CORRETTO | Posizione giusta; in Inkscape non si vedeva. |
| 14 dieci diffusioni | CORRETTO | Circa 310 KB in tutto; in Inkscape non si vedevano. |
| 15 WebP | CORRETTO | Convertita in PNG. JPEG e PNG normali restano quelli originali, senza ricompressione. |
| 16 sedici metodi di fusione | OK | Identici in tutti e sei i programmi. |
| 17 fusione in gruppo o ritaglio | CORRETTO | WebKit e librsvg fondevano attraverso il ritaglio. |
| 18 opacità con bordo | OK | Nessuna doppia banda. |
| 19 ombra enorme | CORRETTO | Veniva tagliata. Nota: Firefox riduce le sfocature oltre un certo limite se ingrandisci molto (visto al 500%). |
| 20 linea sfocata | CORRETTO | Spariva in tutti i programmi. |
| 21 opacità, ombra, ritaglio | CORRETTO | Ordine giusto; ombra assente in Inkscape. |
| 22 ombra di gruppo | CORRETTO | Ombra unica; assente in Inkscape. |
| 23 effetti scalati | CORRETTO | In un gruppo scalato in modo non uniforme la sfocatura si deformava. |
| 24 fusione dentro Aspetto | ASSENTE | Vezeria non ha un metodo di fusione per singola voce di Aspetto. |
| 25 contorno interno ed esterno | OK | Identico. |
| 26 interno con foro | OK | Identico. |
| 27 angoli acuti | OK | Stesso limite (4) da entrambe le parti. |
| 28 tratteggio dispari | OK | Identico. |
| 29 trattini lunghi zero | CORRETTO | Il calcolo non finiva mai ed esauriva la memoria: errore di Vezeria. |
| 30 inizio del tratteggio | CORRETTO | Diverso nei rettangoli arrotondati. |
| 31 scala non uniforme | OK | Il contorno si deforma allo stesso modo. Provato a livello di file, non con la casella "Scala i contorni". |
| 32 quattro contorni e freccia | OK | Ordine giusto. |
| 33 frecce grosse | OK | Identiche: sono tracciati, non marker. |
| 34 frecce colorate e trasparenti | OK | Identiche. |
| 35 sette pennelli | OK | Nessun buco; confrontati anche al 500%. |
| 36 larghezza zero | OK | Identico. |
| 37 bordi condivisi | CORRETTO | Trapelava una riga del fondo: ora zero pixel a 75, 100, 125, 133 e 300%. Vale anche per tela e PDF. |
| 38 intreccio | CORRETTO | Restava un segno lungo il taglio. |
| 39 intreccio semitrasparente | OK | Nessun gradino diverso da Vezeria. |
| 40 morph | CORRETTO | Identico nei browser; in Inkscape mancavano le parti a immagine. |
| 41 estrusione e piega | OK | Identiche. |
| 42 cloni | CORRETTO | Sono copie esplicite, senza &lt;use>. Mancava l'ombra in Inkscape. |
| 43 evenodd e nonzero | OK | Identici. |
| 44 raggio convesso e concavo | OK | Identico: solo curve, nessun arco A. |
| 45 archi e spicchi deformati | OK | Identici. |
| 46 testo piccolo | OK | Solo differenze di antialiasing, più visibili in WebKit. |
| 47 font sovrapposti | OK | Nessun buco con Inter e Roboto. |
| 48 legature, accenti, kerning | OK | Identici. |
| 49 pesi e corsivo | OK | Identici. Vezeria non ha sottolineato e barrato. |
| 50 testo su tracciato | OK | La guida non compare. |
| 51 a capo automatico | OK | Identico. |
| 52 caratteri speciali | CORRETTO | La tabulazione stampava "NO GLYPH". Un carattere assente dal font (per esempio un'emoji) mostra ancora un riquadro. |
| 53 tre effetti | OK | Stesso ordine. |
| 54 ripeti in cerchio con ombra | CORRETTO | Identico; ombra assente in Inkscape. |
| 55 prospettiva | OK | Identica: il gradiente resta dritto, come in Vezeria. |
| 56 scala negativa e ombra | CORRETTO | Dentro un gruppo ruotato o riflesso l'ombra cadeva dalla parte sbagliata. |
| 57 gomma e coltello | OK | Identici. Il costruttore di forme non ha una scena propria. |
| 58 grafo ed esportazione doppia | OK | Due esportazioni danno lo stesso file, per ogni scena. Il nodo "Spargi a caso" usa un seme fisso, ma non ha una scena propria. |
| 59 vincoli e foglio di calcolo | NOTA | Alla riapertura tornano i dati nativi, senza arrotondamenti. Coperto da test generali, senza una scena dedicata. |
| 60 ritaglio ruotato di immagine | CORRETTO | Identico; immagine assente in Inkscape. |
| 61 ritagli annidati | OK | Identici, anche in WebKit. |
| 62 maschera vuota | OK | Nessuna ombra fantasma. |
| 63 foto grande ridotta | CORRETTO | Resta il JPEG originale, invece di un PNG molto più pesante. La nitidezza dipende dal browser. Provata a 2000×1500. |
| 64 ricalco | OK | Zero pixel di fessura, dal 75 al 300%. |
| 65 millimetri | OK | 793,7×1122,5 px, cioè 210×297 mm a 96 dpi. |
| 66 oggetti fuori tavola | OK | Tagliati al bordo. |
| 67 tre tavole | OK | Escono tutte insieme, nelle loro posizioni. |
| 68 coordinate negative | OK | Identico. |
| 69 guide e griglie | OK | Mai esportate. |
| 70 abbondanza e crocini | OK | Mai nell'SVG. |
| 71 virgola italiana | OK | Impossibile: i numeri non dipendono dalla lingua del sistema. |
| 72 NaN e infinito | CORRETTO | Potevano finire nelle trasformazioni e rendere illeggibili i dati nativi alla riapertura. |
| 73 nomi con caratteri speciali | CORRETTO | Alcuni caratteri vietati rompevano l'intero file. |
| 74 ID ripetuti | CORRETTO | Ora hanno un prefisso diverso per ogni disegno. |
| 75 icona 16×16 | CORRETTO | Più decimali per gli oggetti molto ingranditi dalla loro trasformazione. |
| 76 metadati enormi | CORRETTO | Oltre 10 MB si spezzano: il limite è di libxml2. Un file di prova da 10 MB si apre in librsvg e Inkscape. |
| 77 url(#...) | OK | Solo lettere, cifre e trattino. |
| 78 xmlns | OK | Sempre presente. |
| 79 &lt;img>, inline e scheda | OK | Confrontate tutte le scene nei tre modi, in tre motori. |
| 80 Windows e macOS veri | NON PROVATO | Usato WebKitGTK, lo stesso motore di Safari ma non Safari. |
| 81 ridimensionamento | OK | Tutte le scene anche al 200% e quasi tutte (62 su 70) al 500%. |
| 82 validazione | OK | xmllint, resvg, librsvg e Inkscape leggono ogni file. Il validatore W3C in rete non è stato usato. |

## Pixel diversi, in percentuale

Un pixel conta solo se nessun vicino ha un colore simile. L'asterisco segna i valori sopra 0,3%: sono differenze di antialiasing o di riduzione delle foto.

```
                                      chrome   firefox    webkit     resvg      rsvg  inkscape
01_rgb_in_cmyk                       0.00      0.00      0.00      0.00      0.00      0.00   
02_tinta_piatta                      0.00      0.00      0.00      0.00      0.00      0.00   
03_neri                              0.00      0.00      0.00      0.00      0.00      0.00   
04_sovrastampa                       0.14      0.06      0.06      0.08      0.04      0.04   
06_gradiente_rosso_verde             0.00      0.00      0.00      0.00      0.00      0.00   
07_gradiente_trasparente             0.00      0.00      0.00      0.00      0.11      0.11   
08_alfa_minima                       0.00      0.00      0.00      0.00      0.00      0.00   
09_conico                            0.12      0.15      0.17      0.04      0.05      0.06   
10_conico_forme                      0.10      0.10      0.29      0.07      0.08      0.27   
11_punti_liberi                      0.00      0.00      0.00      0.00      0.00      0.00   
12_diffusione                        0.00      0.00      0.00      0.00      0.00      0.00   
13_diffusione_fuori_tavola           0.00      0.03      0.00      0.00      0.00      0.00   
14_dieci_diffusioni                  0.01      0.05      0.11      0.00      0.00      0.00   
15_immagine_webp                     0.00      0.00      0.00      0.00      0.00      0.00   
16_metodi_di_fusione                 0.00      0.00      0.00      0.00      0.00      0.00   
17_fusione_in_gruppo                 0.01      0.02      0.03      0.00      0.00      0.00   
18_opacita_bordo                     0.00      0.00      0.00      0.00      0.00      0.00   
19_ombra_grande                      0.00      0.00      0.00      0.00      0.00      0.00   
20_sfocatura_su_linea                0.00      0.00      0.00      0.00      0.00      0.00   
21_opacita_ombra_ritaglio            0.00      0.00      0.00      0.00      0.00      0.00   
22_ombra_di_gruppo                   0.02      0.02      0.02      0.01      0.00      0.00   
23_effetti_scalati                   0.00      0.00      0.00      0.00      0.00      0.00   
25_contorno_interno_esterno          0.00      0.01      0.12      0.00      0.00      0.00   
26_interno_con_foro                  0.01      0.01      0.07      0.00      0.00      0.00   
27_angoli_acuti                      0.09      0.04      0.15      0.00      0.01      0.01   
28_tratteggio_dispari                0.09      0.09      0.19      0.10      0.02      0.02   
29_puntini                           0.34  *   0.37  *   0.34  *   0.53  *   0.18      0.18   
30_inizio_tratteggio                 0.24      0.25      0.54  *   0.29      0.05      0.05   
31_scala_non_uniforme                0.03      0.03      0.12      0.05      0.01      0.01   
32_quattro_contorni_frecce           0.06      0.06      0.23      0.05      0.01      0.01   
33_frecce_grosse                     0.01      0.02      0.17      0.00      0.00      0.00   
34_frecce_colorate                   0.00      0.00      0.08      0.00      0.00      0.00   
35_pennelli                          0.17      0.17      0.72  *   0.00      0.01      0.01   
36_larghezza_zero                    0.01      0.01      0.16      0.00      0.00      0.00   
37_bordi_condivisi_bianco            0.01      0.00      0.00      0.00      0.00      0.00   
37b_bordi_condivisi_nero             0.00      0.00      0.03      0.00      0.00      0.00   
38_intreccio                         0.15      0.28      0.04      0.23      0.02      0.02   
39_intreccio_semitrasparente         0.00      0.00      0.00      0.01      0.00      0.00   
40_morph                             0.02      0.03      0.17      0.00      0.00      0.00   
41_estrusione_piega                  0.01      0.01      0.04      0.00      0.01      0.01   
42_cloni                             0.02      0.02      0.33  *   0.01      0.01      0.01   
43_regole_di_riempimento             0.00      0.00      0.11      0.00      0.00      0.00   
44_raggio_angoli                     0.01      0.02      0.06      0.00      0.00      0.00   
45_archi                             0.20      0.19      0.38  *   0.07      0.01      0.01   
46_testo_piccolo                     0.36  *   0.35  *   1.96  *   0.01      0.11      0.11   
47_font_variabili                    0.01      0.01      0.51  *   0.00      0.03      0.03   
48_legature                          0.08      0.08      0.45  *   0.00      0.07      0.07   
49_pesi_corsivo                      0.16      0.14      0.62  *   0.00      0.03      0.03   
50_testo_su_tracciato                0.05      0.05      0.23      0.00      0.00      0.00   
51_riquadro_di_testo                 0.17      0.18      0.21      0.00      0.06      0.06   
52_caratteri_speciali                0.03      0.03      0.16      0.00      0.00      0.00   
53_tre_effetti                       0.00      0.00      0.03      0.00      0.00      0.00   
54_ripeti_e_specchio                 0.10      0.09      0.10      0.09      0.09      0.09   
55_prospettiva                       0.01      0.01      0.13      0.00      0.00      0.00   
56_scala_negativa                    0.00      0.00      0.00      0.00      0.00      0.00   
57_gomma_coltello                    0.16      0.20      0.19      0.20      0.00      0.00   
58_grafo                             0.00      0.00      0.07      0.00      0.00      0.00   
60_ritaglio_immagine                 0.00      0.00      0.00      0.00      0.00      0.00   
61_ritagli_annidati                  0.00      0.00      0.00      0.00      0.00      0.00   
62_maschera_vuota                    0.00      0.00      0.00      0.00      0.00      0.00   
63_foto_grande                       0.63  *   0.92  *   0.00      0.00      0.89  *   0.89  *
64_ricalco                           0.00      0.00      0.00      0.00      0.00      0.00   
65_millimetri                        0.29      0.29      0.29      0.26      0.13      0.13   
66_fuori_tavola                      0.01      0.01      0.01      0.02      0.01      0.01   
67_tre_tavole                        0.01      0.02      0.01      0.01      0.00      0.00   
68_coordinate_negative               0.02      0.02      0.09      0.01      0.01      0.01   
72_valori_degeneri                   0.00      0.01      0.03      0.00      0.00      0.00   
73_nomi_difficili                    0.00      0.00      0.00      0.00      0.00      0.00   
75_icona_16                          0.15      0.17      0.44  *   0.13      0.00      0.00   
90_killer                            0.01      0.01      0.06      0.00      0.01      0.02
```
