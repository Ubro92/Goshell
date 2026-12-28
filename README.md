# Goshell

Menu laterale leggero per Legion Go (e altri handheld Windows), scritto in Rust.
Un solo eseguibile portable.

## Uso

1. Scarica `goshell.exe` dall'ultima [Release](https://github.com/Ubro92/Goshell/releases/latest) e mettilo in una cartella in cui puoi scrivere (non `Programmi`).
2. Avvialo: si apre il menu e resta l'icona nell'area di notifica.

| Azione | Comando |
|---|---|
| Apri / chiudi | `Ctrl+Alt+G`, Vista + Menu, icona di notifica |
| Cambia scheda | LB / RB, `Q` / `E` |
| Muoviti e conferma | croce o levetta sinistra, A, frecce, Invio, tocco |
| Indietro | B, `Esc` |
| Personalizza Rapide | Y |

Eseguibile non firmato: al primo avvio Windows SmartScreen può chiedere conferma.

## Cosa fa la versione 0.1

- **Rapide** (personalizzabile): CPU, RAM, batteria, modalità energetica di Windows, luminosità, volume, microfono, tastiera, schermata, desktop, attività.
- **Schermo**: risoluzione e frequenza, con ripristino automatico dopo 15 secondi senza conferma.
- **Sistema**: avvio con Windows, disattivazione Game Bar, lettura di `DeviceForm`, aggiornamento.

Non ancora presenti: TDP e ventole, mappatura dei controlli, luci RGB, OptiScaler, libreria giochi.
Il menu non blocca i comandi del controller verso il gioco.

## Portable

Le impostazioni stanno in `goshell.ini`, accanto all'eseguibile. Fuori dalla cartella vengono scritte solo le
chiavi di registro che attivi dal menu (avvio automatico, Game Bar). Se sposti la cartella, avvialo una volta a mano.

## Aggiornamento

**Sistema → Cerca aggiornamenti**: scarica l'ultima Release, controlla lo SHA-256, sostituisce l'eseguibile e riavvia.
Il controllo parte solo quando lo chiedi. Per pubblicare una versione basta alzare `version` in `Cargo.toml` su `main`.

## Compilare

```
cargo build --release
```

`docs/banco-prova.html` è il prototipo interattivo dell'interfaccia (con dati di esempio).
