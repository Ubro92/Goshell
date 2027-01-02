# Changelog

## 0.23.1
- Tasto Giroscopio: l'evidenziazione era scambiata fra tablet e controller destro. Ora la sagoma illuminata e la scritta corrispondono a quello che si accende.

## 0.23.0
- Overlay: fotogrammi generati. Se il driver (AFMF) o il gioco li segnalano a Windows, la riga mostra i reali e quelli a schermo (FG); la colonna ha anche la voce dedicata.
- Registrazione: la scelta fra Game Bar e AMD è in Impostazioni, sotto «Disattiva Game Bar». Con la Game Bar disattivata si usa AMD.
- Tasto Giroscopio: niente riquadro di selezione, si illumina la sagoma scelta e la scritta dice quale.
- Giroscopio dei controller, nuova voce «Libero»: sensori accesi e inviati al PC senza mappatura.

## 0.22.0
- Controller staccati e ricollegati: i comandi tornano senza riavviare Goshell. Il canale viene riaperto se per 3 secondi non arrivano i tasti, e luci e levette del giroscopio vengono rimesse.
- Overlay, FPS: fotogrammi al secondo e tempo del fotogramma nella riga; nella colonna anche media, massimo, 1% e 0,1% low con grafico. Richiede Goshell come amministratore.
- Overlay, GPU: temperatura, punto caldo, frequenze, potenza e tensione letti dalla libreria AMD del driver grafico (se il driver li fornisce).
- La diagnostica riporta anche i rapporti ricevuti dai controller, gli eventi dei fotogrammi e i valori AMD.

## 0.21.2
- Giroscopio come levetta: "Levetta S" e "Levetta D" ora muovono la levetta scelta. Prima i valori mandati al controller erano sfalsati: la destra chiedeva il mouse e la sinistra chiedeva la levetta destra.

## 0.21.1

- Tastiera: il tasto rapido e la libreria aprono la tastiera touch di Windows, quella con la disposizione «Gamepad», al posto della vecchia tastiera su schermo.
- Libreria: la tastiera si apre da sola nei campi di testo e si chiude all'uscita; il riquadro sta in alto per non finirle sotto.
- Libreria: aprire la tastiera non chiude più la libreria, e mentre è aperta il controller scrive senza muovere anche i menu.

## 0.21.0

- Nuovo overlay delle prestazioni (Prestazioni → Overlay, tasto rapido «Overlay» o `Ctrl+Alt+O`): una riga alta quanto la banda nera di un gioco 16:9, in tre stili (Barra, Isole, Strumenti), oppure una colonna estesa con ogni thread della CPU, GPU, memoria ed energia. Posizione e sfondo si regolano.
- Le misure usano le sole interfacce di Windows, senza driver; il processo dell'overlay esiste solo mentre è acceso.
- Registrazione: in Home → Personalizza si sceglie fra Game Bar e AMD Software. Con AMD si usano le sue scorciatoie (lette dal registro) e la cartella «Radeon ReLive».
- La diagnostica riporta le impostazioni di registrazione di AMD e le misure dell'overlay.
- Non ancora presenti nell'overlay: FPS, temperatura, frequenza e potenza della GPU. L'overlay può non comparire sui giochi a schermo intero esclusivo.

## 0.20.0

- Home: il giroscopio è un unico tasto doppio nella griglia rapida, con la Legion Go divisa in tre zone (sinistro, tablet, destro) da toccare.
- Home: «Registra», «Ultimi 30 s», «Cattura di gioco» e «Cartella video» sono tasti rapidi come gli altri, da riordinare o nascondere. Di serie compaiono i primi due.

## 0.19.0

- Nuova icona del programma: il marchio GoShell in cobalto e viola, senza sfondo.
- Nuova icona di notifica: marchio intero o sola G (Sistema → Aspetto).
- Il colore dell'icona di notifica segue il tema (colore dei LED, o accent di Windows) oppure si fissa dalla tavolozza. Si aggiorna solo quando qualcosa cambia.

## 0.18.0

- Giroscopio: per ogni sensore si sceglie il comportamento (pad: mouse, levetta sinistra o destra; tablet: mouse). L'interruttore in Home accende e spegne quello scelto.
- Le regolazioni si vedono e si preparano anche a giroscopio spento.

## 0.17.0

- Home: un interruttore per ogni giroscopio (sinistro, destro, tablet), da accendere da soli, in coppia o tutti.
- Codice diviso in librerie riutilizzabili (cartella `crates/`):

| Libreria | Contenuto |
|---|---|
| `legion-controller` | canale HID, tasti e cariche, vibrazione, touchpad, sospensione |
| `legion-rgb` | LED degli analogici |
| `legion-gyro` | giroscopi: firmware e uso come mouse |
| `legion-mapping` | mappatura dei tasti |
| `legion-power` | modalità termiche, TDP, ventola, ricarica |

- Pulizia: tolta la vecchia prova del giroscopio e unificato il codice ripetuto.

## 0.16.0

- Giroscopio dei pad: se una risposta del controller si perde, Goshell riprova; se non arriva comunque c'è il tasto «Riprova».
- La barra di Windows viene nascosta finché il menu o la libreria sono aperti, e torna alla chiusura.
- Home: risoluzioni come tasti rapidi (fino a 4), scelte da «Personalizza Home». La voce «Risoluzione» va accesa nello stesso pannello.

## 0.15.0

- Il mouse da giroscopio dei controller è mosso da Goshell leggendo i sensori (quello del firmware non muove il puntatore). Levetta sinistra e destra restano al firmware.

## 0.14.0

- Protocollo dei controller documentato in `docs/protocollo-controller.md`.

## 0.13.0

- Giroscopio corretto: i valori dell'uscita erano sfalsati di uno. Ora mouse e levette sono quelli di Legion Space, tutti gestiti dal firmware del controller.
- Tre giroscopi indipendenti: sinistro, destro e corpo tablet (solo mouse, tramite i sensori di Windows).

## 0.12.0

- Cursori: tocco diretto e trascinamento fluido; le frecce muovono di 1 (più svelte tenendo premuto).
- Home: Wi-Fi e Bluetooth separati; sezione Registrazione (avvia/ferma, ultimi 30 s, cattura, cartella video) tramite Game Bar.

## 0.11.0

- Giroscopio: interruttore acceso/spento e nuova modalità «Mouse», gestita da Goshell.
- Home: muto e microfono fra i tasti rapidi, che ora si scelgono e riordinano; nuovi: mouse gyro, ritaglio, registra, Wi-Fi e BT, notifiche, proietta, impostazioni, chiudi app.

## 0.10.0

- Curva ventola (scheda Prestazioni): profili Silenziosa, Standard, Fresca e Mia, grafico e modifica punto per punto, con minimi di sicurezza alle alte temperature.

## 0.9.1

- Ventola: «Al massimo» ora rientra nella modalità Personal. perché il controllore lo applichi; nuovo «Curva della ventola → Ripristina»; la diagnostica riporta la curva in uso.

## 0.9.0

- Giroscopio (scheda Controller): per ogni controller levetta sinistra o destra, tasto da tenere premuto, sensibilità, assi invertiti. Lo gestisce il firmware del controller.
- Menu del gioco: intensità, specchiatura e colori dell'effetto; GIF animata; copertine da SteamGridDB (chiave gratuita, Ctrl+V per incollarla).
- Opzioni libreria: aggiunta da indirizzo, modifica dell'avvio, salvataggio e ripristino di un backup.

## 0.8.0

- Copertine anche in formato orizzontale, con immagini proprie (Steam, GameShelf o scelte da file).
- Gli effetti di GameShelf: uno per tutti i giochi oppure uno per singolo gioco (menu del gioco, tasto Y). Le scelte fatte in GameShelf vengono lette.
- Sorgenti da accendere e spegnere, nome dello store sulle copertine.

## 0.7.0

- Due processi: quello sempre attivo non carica la grafica; l'interfaccia esce 20 secondi dopo la chiusura.
- Mappatura: posteriori, Legion L/R e combo con qualsiasi tasto di tastiera (anche con Ctrl, Alt, Maiusc, Win).
- Sfondo condiviso fra menu e libreria, anche da immagine.
- RGB: alternanza fra accento di Windows e colore netto.
