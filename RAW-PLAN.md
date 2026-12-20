# FastBridge · Extinderea suportului RAW

[Rezultate 1.2.2](RAW.md) · [Catalog](RAW-cameras.html) · [Mostre publice](raw-1.2.2.csv)

Lucrăm direct cu specificațiile formatelor, cu biblioteci open-source și cu mostre publice verificabile. Nu este necesară scanarea colecției personale.

## 1.2.2 · Implementat pe Windows x64

- Sigma X3F, Sinar STI, RAW Raspberry Pi OV5647 și IMX477, DNG monocrom și DNG LinearRaw JPEG XL în configurația testată.
- Previzualizare HEVC HDR PQ în CR3 pe Canon R8 și R5 Mark II.
- 57 de mostre publice suplimentare, inclusiv 4 cazuri în afara filtrului. 14 exporturi JPEG/TIFF pe 7 imagini. Catalogul separă datele senzorului de previzualizări.

## Următoarele priorități

1. **Nikon și JPEG XL.** Reproducem avertismentul pe Z5 II cu mai multe mostre HE și cu o referință independentă. Testăm HE★ pe Z8, Z9 și Z6 III. Pentru iPhone căutăm originale DNG cu compresia 52546, inclusiv variante cu mai multe benzi sau dale. Verificăm orientarea, balansul de alb, matricea de culoare și luminile puternice.
2. **Viteză și memorie.** Măsurăm întâi X-Trans pe X-T5, X-H2 și X100VI. Separăm timpul pentru miniatură de demosaic și editare. Pentru cele șase cazuri fără previzualizare utilă testăm decodarea redusă și memorarea pe disc. Comparăm cinci runde cu cache gol și cinci cu cache populat, mediana, p95 și memoria procesului. Păstrăm ținta orientativă de 400 MB la navigare. Verificăm separat memoria GPU și revenirea după închiderea editorului.
3. **GoPro și formate rare.** GPR folosește VC-5 în container DNG. Avem probe HERO5 și HERO11. Evaluăm decodorul [GoPro](https://github.com/gopro/gpr) și licențele înainte de integrare. Casio CAM, Sony ARQ, Light LRI și ARRI ARI au nevoie de verificări separate. Pentru BAY, CAP, DCS, K25, MEF, PTX și QTK căutăm probe cu proveniență verificată.
4. **Fișiere mari.** Testăm GFX și Phase One peste 100 MP înainte de schimbarea limitelor. Evaluăm decodarea pe regiuni sau pe disc. Păstrăm previzualizarea independentă.
5. **Platforme și distribuție.** Repetăm testele pe Windows ARM64 și Linux x64/ARM64. Separăm rezultatele CI de testele pe dispozitiv. Înainte de publicarea binarelor revizuim [nota ticoraw](https://github.com/lukaj99/ticoraw#patent-notice).

Pentru fiecare variantă nouă înregistrăm camera, compresia, suma SHA-256, previzualizarea, rezultatul în editor și testele de export. Verificarea culorii și a calității vizuale rămâne distinctă de deschiderea fișierului.