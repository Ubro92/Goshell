# Goshell

Menu laterale leggero per Legion Go (e altri handheld Windows), scritto in Rust.
Un solo eseguibile portable.

## Uso

1. Scarica `goshell.exe` dall'ultima [Release](https://github.com/Ubro92/Goshell/releases/latest) e mettilo in una cartella in cui puoi scrivere (non `Programmi`).
2. Avvialo: si apre il menu e resta l'icona nell'area di notifica.

| Azione | Comando |
|---|---|
| Apri / chiudi | `Ctrl+Alt+G`, Vista + Menu, icona di notifica |
| Libreria giochi | `Ctrl+Alt+L`, prima voce di Rapide, menu dell'icona di notifica |
| Cambia scheda | LB / RB, `Q` / `E` |
| Muoviti e conferma | croce o levetta sinistra, A, frecce, Invio, tocco |
| Indietro | B, `Esc` |
| Personalizza Rapide | Y |

Eseguibile non firmato: al primo avvio Windows SmartScreen può chiedere conferma.

## Cosa fa la versione 0.4

- **Rapide** (personalizzabile): libreria, CPU, RAM, batteria, modalità energetica di Windows, luminosità, volume, microfono, tastiera, schermata, desktop, attività.
- **Prestazioni** (Legion Go 83E1, da amministratore): modalità Silenzioso, Bilanciato, Prestazioni, Personalizzato; TDP (SPL, SPPT, FPPT) entro i limiti del firmware; temperatura e ventola; ventola al massimo e ricarica fino all'80% se il firmware li espone.
- **Schermo**: risoluzione e frequenza, con ripristino automatico dopo 15 secondi senza conferma.
- **Controller**: vibrazione, touchpad, sospensione da inattivi, luci degli analogici.
- **Sistema**: avvio con Windows, copertine, disattivazione Game Bar, `DeviceForm`, diagnostica, aggiornamento.
- **Libreria**: a tutto schermo, giochi di Steam, Epic, Xbox, GOG, Ubisoft, EA e Rockstar. Y nasconde, X aggiorna, LB/RB cambia store.

Da verificare su hardware reale: scrittura del TDP, limite di ricarica, ventola, comandi dei controller e luci.
Non ancora presenti: overlay delle prestazioni in gioco, curve ventole, mappatura e combo con i tasti Legion, OptiScaler.
Il menu non blocca i comandi del controller verso il gioco.

## Libreria e GameShelf

Se il widget GameShelf è installato, Goshell ne legge (senza modificarli) titoli, nascosti, recenti, ordine,
giochi aggiunti a mano e copertine. I dati di Goshell stanno in `library`, accanto all'eseguibile.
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
