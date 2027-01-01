# Goshell

Menu laterale leggero per Legion Go (e altri handheld Windows), scritto in Rust.
Un solo eseguibile portable.

## Uso

1. Scarica `goshell.exe` dall'ultima [Release](https://github.com/Ubro92/Goshell/releases/latest) e mettilo in una cartella in cui puoi scrivere (non `Programmi`).
2. Avvialo: si apre il menu e resta l'icona nell'area di notifica.

| Azione | Comando |
|---|---|
| Apri / chiudi | Legion R, Vista + Menu, `Ctrl+Alt+G`, icona di notifica |
| Libreria giochi | Legion L, `Ctrl+Alt+L`, voce della Home, menu dell'icona di notifica |
| Cambia scheda | LB / RB, `Q` / `E` |
| Muoviti e conferma | croce o levetta sinistra, A, frecce, Invio, tocco |
| Indietro | B, `Esc` |
| Personalizza Home | Y |

Eseguibile non firmato: al primo avvio Windows SmartScreen può chiedere conferma.

## Cosa fa la versione 0.6

- **Home** (riordinabile): libreria, CPU, RAM, batteria, modalità energetica di Windows, luminosità, volume, microfono, tastiera, schermata, desktop, attività.
- **Prestazioni** (Legion Go 83E1, da amministratore): modalità Silenzioso, Bilanciato, Prestazioni, Personalizzato; TDP (SPL, SPPT, FPPT) entro i limiti del firmware; temperatura e ventola; ventola al massimo e ricarica fino all'80% se il firmware li espone.
- **Schermo**: risoluzione e frequenza, con ripristino automatico dopo 15 secondi senza conferma.
- **Controller**: mappatura di Y1, Y2, Y3, M2, M3; azioni di Legion L/R e combo con Legion L; prova dei tasti; RGB (con colori netti ed effetto "I miei" sui colori scelti); vibrazione, touchpad, sospensione.
- **Batterie**: disegno della Legion Go con le cariche di console e due controller.
- **Sistema**: avvio con Windows, copertine, disattivazione Game Bar, `DeviceForm`, diagnostica, aggiornamento.
- **Libreria**: a tutto schermo, giochi di Steam, Epic, Xbox, GOG, Ubisoft, EA e Rockstar. Y (o tocco prolungato) apre il menu del gioco: preferito, categorie, rinomina, copertina da file, nascondi. Il tasto Menu apre le opzioni: dimensione e formato delle copertine, titoli, effetto, sfondo, ordine, aggiunta di un gioco, aggiornamento.
- **OptiScaler**: installa, aggiorna e rimuove l'ultima versione ufficiale nel gioco scelto, rimettendo i file sostituiti. Rifiuta le cartelle con EasyAntiCheat o BattlEye.

Da verificare su hardware reale: scrittura del TDP, limite di ricarica, ventola, comandi dei controller, lettura dei tasti Legion e delle batterie, mappatura, effetto "I miei", installazione di OptiScaler.
Non ancora presenti: overlay delle prestazioni in gioco, curve ventole, rimappatura di M1, profili per gioco, regolazioni di OptiScaler dal menu, GIF e copertine orizzontali nella libreria.
Il menu non blocca i comandi del controller verso il gioco. L'effetto "I miei" è animato da Goshell (10 aggiornamenti al secondo), quindi si ferma se il programma è chiuso.

## Libreria e GameShelf

Se il widget GameShelf è installato, Goshell ne legge (senza modificarli) titoli, nascosti, recenti, ordine,
giochi aggiunti a mano, categorie e copertine. I dati di Goshell stanno in `library`, accanto all'eseguibile.
Le copertine mancanti si cercano su Steam inviando il titolo del gioco; si disattiva da **Sistema → Scarica le copertine**.
Per usare un'immagine propria: `library\covers\<id>.custom.jpg` (per esempio `steam_620.custom.jpg`).

## Amministratore

Il controllo TDP usa le classi WMI di Lenovo, che richiedono l'amministratore. Si attiva da **Prestazioni → Controllo TDP**;
da allora l'avvio con Windows usa un'attività pianificata. Attenzione: con un eseguibile in una cartella scrivibile
dall'utente, un altro programma potrebbe sostituirlo e ottenere gli stessi permessi.

## Portable

Le impostazioni stanno in `goshell.ini`, accanto all'eseguibile. Fuori dalla cartella vengono scritte solo le
chiavi di registro che attivi dal menu (avvio automatico, Game Bar) e l'eventuale attività pianificata "Goshell". Se sposti la cartella, avvialo una volta a mano.

## Aggiornamento

**Sistema → Cerca aggiornamenti**: scarica l'ultima Release, controlla lo SHA-256, sostituisce l'eseguibile e riavvia.
Il controllo parte solo quando lo chiedi. Per pubblicare una versione basta alzare `version` in `Cargo.toml` su `main`.

## Compilare

```
cargo build --release
```

`docs/banco-prova.html` è il prototipo interattivo dell'interfaccia (con dati di esempio).

## Riferimenti

I comandi dei LED seguono quanto documentato dal driver Linux `hid-lenovo-go`, da
[Handheld Daemon](https://github.com/hhd-dev/hhd) e da [LegionGoRemapper](https://github.com/aarron-lee/LegionGoRemapper).

## Novità 0.12

- Cursori: tocco diretto e trascinamento fluido; le frecce muovono di 1 (più svelte tenendo premuto).
- Home: Wi-Fi e Bluetooth separati; sezione Registrazione (avvia/ferma, ultimi 30 s, cattura, cartella video) tramite Game Bar.

## Novità 0.18

- Giroscopio: per ogni sensore si sceglie il comportamento (pad: mouse, levetta sinistra o destra; tablet: mouse). L'interruttore in Home accende e spegne quello scelto.
- Le regolazioni si vedono e si preparano anche a giroscopio spento.

## Novità 0.17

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

## Novità 0.16

- Giroscopio dei pad: se una risposta del controller si perde, Goshell riprova; se non arriva comunque c'è il tasto «Riprova».
- La barra di Windows viene nascosta finché il menu o la libreria sono aperti, e torna alla chiusura.
- Home: risoluzioni come tasti rapidi (fino a 4), scelte da «Personalizza Home». La voce «Risoluzione» va accesa nello stesso pannello.

## Novità 0.15

- Il mouse da giroscopio dei controller è mosso da Goshell leggendo i sensori (quello del firmware non muove il puntatore). Levetta sinistra e destra restano al firmware.

## Novità 0.14

- Protocollo dei controller documentato in `docs/protocollo-controller.md`.

## Novità 0.13

- Giroscopio corretto: i valori dell'uscita erano sfalsati di uno. Ora mouse e levette sono quelli di Legion Space, tutti gestiti dal firmware del controller.
- Tre giroscopi indipendenti: sinistro, destro e corpo tablet (solo mouse, tramite i sensori di Windows).

## Novità 0.11

- Giroscopio: interruttore acceso/spento e nuova modalità «Mouse», gestita da Goshell.
- Home: muto e microfono fra i tasti rapidi, che ora si scelgono e riordinano; nuovi: mouse gyro, ritaglio, registra, Wi-Fi e BT, notifiche, proietta, impostazioni, chiudi app.

## Novità 0.10

- Curva ventola (scheda Prestazioni): profili Silenziosa, Standard, Fresca e Mia, grafico e modifica punto per punto, con minimi di sicurezza alle alte temperature.

## Novità 0.9.1

- Ventola: «Al massimo» ora rientra nella modalità Personal. perché il controllore lo applichi; nuovo «Curva della ventola → Ripristina»; la diagnostica riporta la curva in uso.

## Novità 0.9

- Giroscopio (scheda Controller): per ogni controller levetta sinistra o destra, tasto da tenere premuto, sensibilità, assi invertiti. Lo gestisce il firmware del controller.
- Menu del gioco: intensità, specchiatura e colori dell'effetto; GIF animata; copertine da SteamGridDB (chiave gratuita, Ctrl+V per incollarla).
- Opzioni libreria: aggiunta da indirizzo, modifica dell'avvio, salvataggio e ripristino di un backup.

## Novità 0.8

- Copertine anche in formato orizzontale, con immagini proprie (Steam, GameShelf o scelte da file).
- Gli effetti di GameShelf: uno per tutti i giochi oppure uno per singolo gioco (menu del gioco, tasto Y). Le scelte fatte in GameShelf vengono lette.
- Sorgenti da accendere e spegnere, nome dello store sulle copertine.

## Novità 0.7

- Due processi: quello sempre attivo non carica la grafica; l'interfaccia esce 20 secondi dopo la chiusura.
- Mappatura: posteriori, Legion L/R e combo con qualsiasi tasto di tastiera (anche con Ctrl, Alt, Maiusc, Win).
- Sfondo condiviso fra menu e libreria, anche da immagine.
- RGB: alternanza fra accento di Windows e colore netto.
