---
kind: overview
translated_from: {source: md/master.md, sha256: 69e4077bf82c56c2a07be166d0134bee439d7a11a9b56f4b5be60b0950d6021b, lang: de}
---

# asum — das universelle Asset-Register

## Die Produktreferenz des einen Asset-Registers — Facetten, Klassen, Identität, das Ereignisprotokoll, Zusammenführung und Migration

*Leser: Produktmanagement, Sales Engineering, Betreiber, die Entwickler der Familie*

**aomation GmbH**

*Übersichtsdokument*

*Die Produktreferenz der Familie **asum** (Repo `ao-asum`). Begleitdokumente:*

- *[architecture](./architecture.md) — die technische Spezifikation;*
- *[commands](./commands.md) — die Kommando-Referenz;*
- *[assets](./assets.md) — was die Familie liest und schreibt.*

| | |
|---|---|
| Einordnung | **Produkt · Asset Management** |
| Standard | ISO 55000 — ein Asset ist ein „Gegenstand, eine Sache oder eine Einheit mit potenziellem oder tatsächlichem Wert für eine Organisation“ |
| Zulieferer | `ao-aspm` (die Anlagen-Aktivitäten), `ao-asim` (die ICT-Aktivitäten), `ao-disc` (Discovery) |
| Crates | `asum-lib-stor` (der Speicher) · `aoex-asum` (die Familien-CLI) |
| Oberflächen | CLI `aoex asum <command>` (eine Karte je Kommando) · GUI: das Fenster „Assets“ · REST: `aoex asum serve` (`/api/v1/asum`) |
| Zustand | eine redb-Datei, `$AO_ASUM_STORAGE_REGISTER`, sonst `$AO_DATA/asum/asum.redb` |
| Meldungen | `ASUM<nnnn><severity>`, Katalog `specs/msgs/messages.yaml` |

## Wofür es da ist

- Ein Register für jedes Asset des Bestands: eine Förderpumpe, ein Servicewagen, ein CT-Scanner, ein Rack-Server, eine VM, ein SaaS-Abonnement.
- Der Standard kennt keine Trennung zwischen physisch und ICT, daher hat auch das Register keine.
- Im eigenen Text von AO lautet das Wort **Asset**; „universelles Asset“ steht nur dort, wo der Text es der alten Trennung gegenüberstellt.

## Das Facettenmodell

- Eine **Facette** sagt, woraus ein Asset besteht; sie ist eine Tatsache über das Ding.
- Eine **Sicht** sagt, wie das Asset verwaltet wird (stewardship, offering, consumption, condition); jede Sicht kann auf jede Facette blicken.

| Facette | beantwortet | hält |
|---|---|---|
| physical | Hat es einen Körper? | Hersteller, Modell, Seriennummer, Ort, Masse, Leistung, Zähler |
| compute | Verarbeitet es? | Prozessoren und Steuerungen (CPU, GPU, ECU, PLC), Arbeitsspeicher, Datenspeicher |
| software | Führt es Code aus? | Firmware, Betriebssystem, Software, Lizenzen, Update-Kanal |
| connectivity | Kommuniziert es? | Schnittstellen, Adressen, Protokolle, Exposition |
| data | Erzeugt oder hält es Daten? | Arten, Klassifizierung, Aufbewahrung |
| autonomy | Handelt es selbstständig? | Stufe (none · assisted · supervised · autonomous), Sicherheitsfunktionen, Aufsicht, Steuerung |

- Ein Asset trägt nur die Facetten, für die es Belege gibt.
- Jede Facette trägt ihren Beleg: die Familie, die sie geschrieben hat, den Zeitpunkt und die Konfidenz.
- Eine **Klasse** benennt, was ein Asset ist und welche Facetten es haben soll.
- Eine Facette, die die Klasse erwartet und die dem Asset fehlt, ist eine **Lücke** — die Vollständigkeit des Registers.
- Der Bestand legt neben dem eingebauten Katalog eigene Klassen fest (`aoex asum define class`): die Facetten, die ein Asset der Klasse haben soll, und die eigenen **Attribute** der Klasse — die UDI eines Medizinprodukts, die Sicherheitsstufe einer Steuerung, die Netzzone eines Geräts — jedes mit einem Typ (`text`, `number`, `bool`, `date`), Pflicht oder nicht.
- Die Attributwerte eines Assets schreibt `aoex asum set attributes`, jeder geprüft gegen seine Klasse; ein Pflichtattribut, das dem Asset fehlt, ist ebenfalls eine Lücke.
- Ein Asset einer Klasse, die niemand festgelegt hat, hat keine Erwartungen und keine Lücken.
- Der Ort eines Assets ist ein Wert seiner physischen Facette; die **Orte** (`aoex asum define place`) geben ihm eine Hierarchie — Standort, Gebäude, Etage, Raum, Zone, mit Koordinaten — und die Namen, die plnt, asim und aspm für denselben Ort haben.
- Ein Datensatz, der geschrieben wurde, bevor es Facetten gab, liest seine alte exklusive Art als Klasse und die Facetten, die diese Art impliziert.

## Identität

- `AssetId` ist inhaltsadressiert aus dem primären Identitätsschlüssel, unter dem das Asset angelegt wurde.
- Eine Sichtung, die den gespeicherten Primärschlüssel als Alias nennt und einen anderen Primärschlüssel mitbringt, verschiebt das Asset auf diesen Schlüssel; ID, Ereignisse und Datensätze bleiben.
- `Code{namespace, code}` ist der Code eines Registers (`aspm:PMP-01`); die Groß-/Kleinschreibung des Codes bleibt erhalten.
- `Serial{manufacturer, serial}` ist die Seriennummer eines Herstellers; sie wird ohne Groß-/Kleinschreibung, Leerzeichen und Bindestriche verglichen.
- Ein Asset kann beliebig viele weitere Schlüssel als Aliasse halten (FQDN, MAC, Seriennummer, Code …).
- Assets, die die Identifikationsregeln zu einem machen, sind ein Asset: `merge` vereint sie; die eingebaute Regel ist dieselbe Seriennummer.
- Der Bestand nennt eigene Identifikationsregeln (`define identification-rule --keys --class --priority`); die erste Regel nach Priorität, die auf beiden Seiten Werte findet, entscheidet, ob zwei Assets eines sind.
- Eine Quelle kann für ein Feld maßgeblich sein (`set authority --facet --source`): Ihr Wert bleibt vor dem jeder anderen Quelle, bei einer Zulieferung und in `reconcile`, das die Assets vereint, die die Regeln zu einem machen, und die Prüfungen entscheidet, die die maßgebliche Quelle entscheidet.
- Bei einer Zusammenführung behält das Asset, das das Register am längsten kennt, seine ID.

## Das Ereignisprotokoll

- Jede Änderung eines Assets ist ein Ereignis: `{seq, at, family, what, data}`.
- Das Protokoll ist nur anhängbar: Nichts darin wird bearbeitet oder gelöscht.
- Ein änderndes Kommando nennt das Konto, das es ausgeführt hat (`by` in den Ereignisdaten).
- Ein zusammengeführtes oder gelöschtes Asset behält seine Ereignisse; `show` liest die Ereignisse der in ein Asset zusammengeführten Assets als Teil seiner Historie.
- Eine spätere Sichtung durch Discovery ist Herkunftsnachweis am Asset; wo sie Name, Klasse, Tags oder Metadaten des Assets ändert, nennt ein Ereignis `refreshed` die Änderungen.
- Eine Sichtung frischt die Tag-Schlüssel auf, die sie nennt (`key=value` ersetzt, `key=` entfernt, ein einfaches Tag wird hinzugefügt), und die Metadatenfelder, die sie angibt; jedes andere Tag und Feld bleibt.

## Datensätze

- Neben jedem Asset führt der Speicher zwei Datensätze pro Disziplin.
- Der **CI-Datensatz** (icsf-CMDB): Die Auswirkungsanalyse läuft auf den gespeicherten Beziehungen.
- Der **Register-Datensatz** (asfm): der Lebenszyklus; er wird einmal übernommen und durch erneute Discovery nie zurückgesetzt.
- Eine zuliefernde Familie führt ihre eigenen **Datensätze** neben dem Asset: den Anlagen-Datensatz von aspm (Eigentümer, Kritikalität, Zustand, Attribute) unter `aspm`/Code.
- Eine Zusammenführung verschiebt die Datensätze des aufgenommenen Assets zu dem Asset, das bleibt.

## Die Zulieferer

- aspm führt sein Anlagenregister in einer eigenen Datei; `migrate --from aspm` übernimmt dessen Assets, Ereignisse und Datensätze und bringt sie bei einem weiteren Lauf auf den neuen Stand.
- asim nimmt Discovery-Ausgaben in dieses Register auf; seine SAM- und DCIM-Daten bleiben im Speicher von asim.
- disc speist über `StreamingSink<AsumStore>` fortlaufend in dieses Register ein.
- Ein Zulieferer schreibt eine ganze Änderung als eine Transaktion (`AsumStore::atomically`).

## Migration

- `migrate --from aspm` übernimmt die Registerdatei von aspm.
- `migrate --from asim` übernimmt den Speicher von asim.
- Eine Migration ist ein Probelauf, außer mit `--real true`.
- Eine Migration ist wiederholbar: Ein echter Lauf über eine unveränderte Quelle schreibt nichts.
- Ein weiteres `migrate --from aspm` bringt die zuvor übernommenen Assets auf den Stand dessen, was aspm jetzt sagt.
- Eine Migration ändert nie ihre Quelle.
- Ein ankommendes Asset mit einer Identität, die der Speicher bereits hält, wird mit dem gespeicherten Asset zusammengeführt; das am längsten bekannte behält seine ID.

## Grenzen

- Eine Klasse des Bestands hat einen eigenen Code: Eine eingebaute Klasse wird nicht neu festgelegt, und eine Klasse des Bestands nimmt keiner eingebauten eine Facette weg.
- `merge` verbindet nach den Identifikationsregeln des Bestands; ein Bestand ohne Regeln verbindet nur nach Seriennummer.
- Der Identitätsindex hält ein Asset pro Schlüssel: Vor einer Zusammenführung antwortet eine Seriennummer, die zwei Assets tragen, mit dem zuletzt geschriebenen.
- Die SAM- und DCIM-Daten eines asim-Speichers bleiben bei asim; `migrate --from asim` übernimmt die Assets, die Beziehungen und ihre Datensätze.
