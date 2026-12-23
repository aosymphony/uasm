---
kind: overview
translated_from: {source: md/master.md, sha256: c72caa9079bcca04c776ea25bb5f339e233ef2686059c5b7ba284c01f8e5a3a0, lang: de}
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
| Oberflächen | CLI `aoex asum <verb>` (8 Kommandos, je eine Karte) · GUI: das Fenster „Assets“ · REST: `aoex asum serve` (`/api/v1/asum`) |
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
- Ein Asset einer Klasse außerhalb des Katalogs hat keine Erwartungen und keine Lücken.
- Ein Datensatz, der geschrieben wurde, bevor es Facetten gab, liest seine alte exklusive Art als Klasse und die Facetten, die diese Art impliziert.

## Identität

- `AssetId` ist inhaltsadressiert aus dem primären Identitätsschlüssel, unter dem das Asset angelegt wurde.
- Eine Sichtung, die den gespeicherten Primärschlüssel als Alias nennt und einen anderen Primärschlüssel mitbringt, verschiebt das Asset auf diesen Schlüssel; ID, Ereignisse und Datensätze bleiben.
- `Code{namespace, code}` ist der Code eines Registers (`aspm:PMP-01`); die Groß-/Kleinschreibung des Codes bleibt erhalten.
- `Serial{manufacturer, serial}` ist die Seriennummer eines Herstellers; sie wird ohne Groß-/Kleinschreibung, Leerzeichen und Bindestriche verglichen.
- Ein Asset kann beliebig viele weitere Schlüssel als Aliasse halten (FQDN, MAC, Seriennummer, Code …).
- Assets, die eine Seriennummer teilen, sind ein Asset: `merge` vereint sie.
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

- aspm schreibt seine Assets, Ereignisse und Datensätze in dieses Register; es führt keinen eigenen Speicher.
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

- Der Klassenkatalog ist der eingebaute; eigene Klassen eines Bestands werden noch nicht gespeichert.
- `merge` verbindet nur per Seriennummer; eine Verbindung per Registercode über zwei Register hinweg wird nicht angeboten.
- Der Identitätsindex hält ein Asset pro Schlüssel: Vor einer Zusammenführung antwortet eine Seriennummer, die zwei Assets tragen, mit dem zuletzt geschriebenen.
- Die SAM- und DCIM-Daten eines asim-Speichers bleiben bei asim; `migrate --from asim` übernimmt die Assets, die Beziehungen und ihre Datensätze.
