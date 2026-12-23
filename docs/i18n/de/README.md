---
translated_from: {source: ../README.md, sha256: e01817a8efd8a186dc2e5bac102a9714d03e0496e9855f1c208c31c0decde459, lang: de}
---

# asum — universelles Asset Management

Das eine Asset-Register des Bestands.

> **Produkt · Asset Management** · Oberflächen: **CLI** (`aoex asum`) · **GUI** (das Fenster „Assets“) · **REST** (`aoex asum serve`, `/api/v1/asum`)

```bash
aoex asum migrate --from aspm --source "$AO_DATA/aspm/live/register.json"          # dry run
aoex asum migrate --from aspm --source "$AO_DATA/aspm/live/register.json" --real true
aoex asum ingest --files host-01.json rels.json                                    # discovery output
aoex asum set facet --id 3fa2 --facet physical --set serial=CT-4711 --set place=radiology
aoex asum merge                                                                   # dry run: who shares a serial
aoex asum show --code aspm:PMP-01
aoex asum list --gaps true
```

## Was ein Asset ist

- Ein Asset ist alles, was für die Organisation Wert hat (ISO 55000).
- Das Register kennt keine Trennung zwischen physisch und ICT: Eine Pumpe, ein Auto, ein CT-Scanner, ein Server, eine VM und ein SaaS-Abonnement sind alle Assets.
- Woraus ein Asset besteht, sind seine **Facetten**: physical, compute, software, connectivity, data, autonomy.
- Ein Asset trägt nur die Facetten, für die es Belege gibt; eine fehlende Facette bedeutet „nicht bekannt, dass es sie hat“.
- Jede Facette hält fest, wer sie geschrieben hat, wann und wie sicher.
- Wie ein Asset heißt, ist seine **Klasse** (`pump`, `vehicle`, `ct-scanner`, `server`, `vm` …).
- Eine Klasse nennt die Facetten, die sie erwartet; eine Facette, die die Klasse erwartet und die dem Asset fehlt, ist eine **Lücke**.
- Die Management-Sichten (stewardship, offering, consumption, condition) blicken auf die Facetten; sie sind keine Facetten.

## Identität

- Eine `AssetId` pro Asset, inhaltsadressiert aus ihrem primären Identitätsschlüssel.
- Ein Registercode ist ein Schlüssel: `Code{namespace, code}` (`aspm:PMP-01`).
- Die Seriennummer eines Herstellers ist ein Schlüssel: `Serial{manufacturer, serial}`, verglichen ohne Groß-/Kleinschreibung, Leerzeichen und Bindestriche.
- Die Seriennummer ist der natürliche Verknüpfungspunkt: derselbe Scanner auf einem Typenschild und in der Discovery.
- `merge` vereint die Assets, die eine Seriennummer teilen; jeder Schlüssel bleibt als Alias erhalten.

## Wem was gehört

- asum besitzt das Register: Assets, Identitäten, Facetten, Beziehungen und das Ereignisprotokoll.
- aspm führt die Anlagen-Aktivitäten (anschaffen, umsetzen, übertragen, bewerten, buchen, aussondern) in einem eigenen Register, übernommen mit `migrate --from aspm`.
- asim führt die ICT-Aktivitäten (Discovery-Ingest, Software Asset Management, Lizenzen, DCIM) an jedem Asset, das die Facetten hat.
- disc speist Discovery fortlaufend in das Register ein.
- plnt benennt ein Asset über seine asum-ID oder seinen Code und hält keine Kopie.

## Nichts wird bearbeitet oder gelöscht

- Jede Änderung eines Assets ist ein Ereignis: `created`, `facet-set`, `class-set`, `merged`, `migrated` und die aus aspm übernommenen Ereignisse.
- Das Ereignisprotokoll ist nur anhängbar; der Speicher hat keinen Aufruf, der ein Ereignis ändert oder entfernt.
- Ein Asset, das in ein anderes zusammengeführt wurde, behält seine Ereignisse; `show` liest sie als Teil der Historie.

## Die Crates

| Crate | was sie ist |
|---|---|
| `asum-lib-stor` | der Speicher: der fndn-AssetStore über redb-KV und dem Graph-Speicher, die CI- und Register-Datensätze, das Ereignisprotokoll, Facetten, Lücken, Zusammenführung per Seriennummer, Migration |
| `aoex-asum` | die Familien-CLI — jedes Kommando mit seiner Karte unter `specs/run/wf/base/`, geroutet über den gemeinsamen Familien-Router, ihre Meldungen nummeriert als `ASUM…` aus `specs/msgs/messages.yaml` |

| | |
|---|---|
| Einordnung | Produkt · Asset Management |
| Familien-Code | `asum` |
| Speicher | `$AO_ASUM_STORAGE_REGISTER`, sonst `$AO_DATA/asum/asum.redb` |
| Standard | ISO 55000 |

## Dokumente

- [master](docs/md/master.md) — die Produktreferenz.
- [architecture](docs/md/architecture.md) — der Speicher, die Datensätze, das Ereignisprotokoll, die Migration.
- [commands](docs/md/commands.md) — jedes Kommando und seine Flags.
- [assets](docs/md/assets.md) — was das Register hält und was jedes Kommando liest und schreibt.
