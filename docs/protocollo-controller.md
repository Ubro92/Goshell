# Protocollo dei controller Legion Go

Appunti di interoperabilità per scrivere in Rust un codice nostro. Nessun file o codice Lenovo è nel repo.

## Canale

Collezione HID del produttore (usage page `FFA0`), rapporti di 64 byte, PID `6182`-`61EE`.

- Comando: `05 00 <comando> <voce> <lato> [dati…]` (lato: `03` sinistro, `04` destro)
- Risposta: `04 00 <comando> <voce> <lato> [dati…]`
- Ingresso: `04 3C 74 …` (tasti, cariche, sensori)

## Comandi ricavati da `LEGOKZHandle.dll` (Legion Space 1.4.4.41)

Ricavati per analisi statica, in modo automatico: **non sono provati sull'hardware** se non dove indicato sotto.

| comando voce | funzione nella libreria |
|---|---|
| `03 01` | GetDeviceControlAll |
| `03 03` | GetGyroSensorDataReport2SpaceEnable |
| `03 04` | GetGamepadDataReport2OSEnable |
| `03 05` | GetGyroEnable |
| `03 07` | GetTouchPadEnable |
| `03 08` | GetLightingEnable |
| `03 09` | GetAutoSleepTime |
| `03 0b` | GetFPSSwitch |
| `03 0c` | GetFuncDataReport_AtDisableReport2OS |
| `03 0d` | GetShortcutKeysStatus_Heartbeat |
| `03 0e` | GetInputMode |
| `03 10` | GetGyroEnable_Heartbeat |
| `03 11` | GetCloseOldCallback_Heartbeat |
| `03 12` | IsConfigPermanentlySave |
| `04 02` | GetAllMacroRecordData |
| `04 02` | SetDeviceDefault |
| `04 03` | SetGyroSensorDataReport2SpaceEnable |
| `04 04` | SetGamepadDataReport2OSEnable |
| `04 05` | SetGyroEnable |
| `04 06` | SetGyroEnableTemporary |
| `04 07` | SetTouchPadEnable |
| `04 08` | SetLightingEnable |
| `04 0a` | CloseOldCallback |
| `04 0c` | SetFuncDataReport_AtDisableReport2OS |
| `04 0d` | SetShortcutKeysStatus_Heartbeat |
| `04 0e` | SetInputMode |
| `04 0f` | SetGamepadOnorOff_Heartbeat |
| `04 10` | SetGyroEnable_Heartbeat |
| `04 11` | SetCloseOldCallback_Heartbeat |
| `04 12` | SetConfigPermanentlySave |
| `05 01` | GetVibrationAll |
| `05 02` | GetVibrationStatus |
| `05 03` | GetVibrateNotifyState |
| `05 04` | GetVibrationMode |
| `05 05` | GetTouchPadVibrationEnable |
| `05 06` | GetTouchPadVibrationStatus |
| `06 02` | SetVibrationStatus |
| `06 03` | SetVibrateNotifyState |
| `06 04` | SetVibrationMode |
| `06 05` | SetTouchPadVibrationEnable |
| `06 06` | SetTouchPadVibrationStatus |
| `06 07` | TestVibration |
| `07 01` | GetMouseDPIAll |
| `07 02` | GetMouseCurrentDPI |
| `07 03` | GetMouseDPIList |
| `07 04` | GetAllVersion |
| `07 04` | GetFactroyAll |
| `07 04` | GetMouseDPIProfileID |
| `07 04` | GetUSBUID |
| `07 04` | GetUSBVersion |
| `08 02` | SetMouseCurrentDPI |
| `08 04` | SetMouseDPIProfileID |
| `09 01` | GetTriggerParamAll |
| `09 02` | GetTriggerDeadzoneAndMargin |
| `09 03` | GetCustomCurveParam_Trigger |
| `0a 02` | SetTriggerDeadzoneAndMargin |
| `0a 03` | SetCustomCurveParam_Trigger |
| `0a 04` | StartTriggerCalibration |
| `0a 04` | StopTriggerCalibration |
| `0b 01` | GetStickParamAll |
| `0b 02` | GetStickCustomDeadzone |
| `0b 03` | GetCustomCurveParam_Stick |
| `0b 05` | GetCustomCurveParamType |
| `0b 06` | GetPresetCustomCurveParam_Stick |
| `0b 07` | GetJoystickAsMouse |
| `0c 02` | SetStickCustomDeadzone |
| `0c 03` | SetCustomCurveParam_Stick |
| `0c 04` | StartStickCalibration |
| `0c 04` | StopStickCalibration |
| `0c 06` | SetPresetCustomCurveParam_Stick |
| `0c 07` | SetJoystickAsMouse |
| `0d 01` | GetGyroParamAll |
| `0d 02` | GetGyroStatus |
| `0d 03` | GetGyroAsJoystickMap |
| `0d 04` | GetGyroAsMouseMap |
| `0d 05` | GetTriggerMode |
| `0e 02` | SetGyroStatus |
| `0e 03` | SetGyroAsJoystickMap |
| `0e 04` | SetGyroAsMouseMap |
| `0e 05` | SetTriggerMode |
| `0e 06` | StartGyroCalibration |
| `0e 06` | StopGyroCalibration |
| `0f 01` | GetLightingAll |
| `0f 02` | GetLightingMode |
| `0f 03` | GetCurrentLightProfile |
| `0f 03` | GetQuickLightingEffect |
| `10 02` | SetLightingMode |
| `10 03` | SetQuickLightingEffect |
| `10 06` | SetLightingEffectProfileID |
| `11 01` | GetKeyInfoAll |
| `11 02` | GetAllButtonKeysMap |
| `11 02` | GetAllButtonKeysMap2 |
| `11 02` | GetAllKeysMap |
| `11 02` | GetAllKeysMap2 |
| `11 03` | GetFPSTemplateID |
| `11 04` | GetSingleKeyMap |
| `11 04` | GetSingleKeyMap2 |
| `11 06` | GetLegionLRAndMenuViewMode |
| `11 09` | GetMacroRecordData |
| `11 09` | GetMacroRecordVectorData |
| `12 03` | SetFPSTemplateID |
| `12 04` | SetSingleButtonKeyMap2 |
| `12 06` | SetLegionLRAndMenuViewMode |
| `12 07` | SimulatePhysicalKeys |
| `12 08` | ClearAllMacroRecord |
| `12 08` | ClearMacroRecord |
| `12 08` | StartMacroRecord |
| `12 08` | StopMacroRecord |
| `12 0c` | SendSpcialHotkey |
| `12 0d` | SendTransparentTransmissionKeys |
| `b0 01` | GetMainPageInfo |
| `b0 02` | GetMorePageInfo |

## Verificati sulla console (83E1, PID 61EB)

- Luci: lettura e scrittura rispondono.
- `0D 02` / `0E 02` (uscita del giroscopio): risponde. Valori della libreria: 1 spento, 2 mouse, 3 levetta sinistra, 4 levetta destra.
- `04 05` (sensori accesi) e `04 03` (invio dei sensori al PC), valore 1 acceso e 2 spento: con entrambi i dati compaiono nel rapporto di ingresso, byte 34-46 (sinistro) e 47-59 (destro).
- Uscita "mouse" del firmware: accettata, ma sulla console di prova non muove il puntatore.

## Sensori dei controller: l'altra famiglia di comandi

I progetti Handheld Daemon e Handheld Companion (quest'ultimo su Windows) per la Legion Go 1 usano:

- `05 06 6A 02 <lato> 01 01` accende i sensori
- `05 06 6A 07 <lato> 02 01` li manda nel rapporto di ingresso ad alta frequenza (`01` per smettere)

Qui sono riportati solo i byte del protocollo, non il loro codice.
