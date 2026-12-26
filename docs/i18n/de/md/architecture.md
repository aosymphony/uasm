---
kind: architecture
translated_from: {source: md/architecture.md, sha256: e79d39b8e25a86362420ac9f739e9c12c0adb01f1f41d2b5ed88f014bddc0715, lang: de}
---

# asum-Architektur — der Speicher, die Datensätze, das Ereignisprotokoll, die Migration

## Die technische Spezifikation der Familie asum

*Leser: die Entwickler der Familie, Integratoren*

**aomation GmbH**

*Spezifikationsdokument*

## 1. Aufbau

| Teil | Pfad | was es ist |
|---|---|---|
| Speicher | `lib/stor` (`asum-lib-stor`, lib `asum_stor`) | `AsumStore`: der fndn-`AssetStore` über der KV-Schnittstelle |
| CLI | `cli` (`aoex-asum`) | die Kommandos, das Konten-Tor, die Meldungen |
| Oberflächen-Spec | `specs/run/cli/cli.yaml` | generiert von `gen-specs-cli`; eine Build-Eingabe der Router-Oberfläche |
| Karten | `specs/run/wf/base/<command>.yaml`, `specs/run/wf/atomic/<command>.<object>.yaml` | eine Karte pro Kommando |
| Meldungen | `specs/msgs/messages.yaml` | der `ASUM`-Katalog |

## 2. Der Speicher

- Er implementiert `ifas_entity::store::AssetStore`, daher speist Discoverys `StreamingSink<S: AssetStore>` fortlaufend in ihn ein.
- Das Backend ist der fndn-`KvStore`: eingebettetes redb (`AsumStore::open`) oder jeder andere KV-Speicher (`AsumStore::new`).
- Eine Datei hält jede Column Family:

| Column Family | Schlüssel | Wert |
|---|---|---|
| `iasp.assets` | AssetId | das Asset, JSON |
| `iasp.identity` | kanonischer Identitätsschlüssel | AssetId |
| `iasp.rels` | from ‖ to ‖ kind | die Beziehung, JSON |
| `uasm.events` | AssetId ‖ seq (u64, Big-Endian) | das Ereignis, JSON |
| `uasm.states` | AssetId ‖ seq (u64, Big-Endian) | das Asset, wie das Ereignis es hinterließ, JSON; `null`, sobald es das Register verlassen hat |
| `uasm.records` | AssetId ‖ discipline ‖ 0 ‖ key | der Datensatz einer zuliefernden Familie, JSON (ein aus aspm übernommenes Asset: `aspm`/Code) |
| `cmdb.*` | — | die CI-Datensätze und der CMDB-Graph (icsf) |
| `iasf.assets`, `iasf.audit` | AssetId | die Register-Datensätze und ihre Spur (asfm) |

- Die `iasp.*`-Namen sind die, die asims Speicher verwendet; ein asim-Speicher öffnet sich daher als asum-Speicher.
- Das Trait ist synchron; eine interne Current-Thread-Laufzeit von tokio überbrückt zum asynchronen KV-Speicher.
- `default_path()` liefert `$AO_ASUM_STORAGE_REGISTER`, sonst `$AO_DATA/asum/asum.redb`; die Bibliothek ruft es nie von sich aus auf.

## 3. Alles oder nichts

- `staged.rs` ist eine Überlagerung über dem KV-Speicher: Schreibvorgänge landen im Speicher, Lesevorgänge sehen sie, und `commit` wendet sie in einer Schreibtransaktion an.
- `ingest`, `set_facet`, `set_class`, `merge_by_serial` und beide Migrationen laufen über die Überlagerung.
- Ein Fehler an beliebiger Stelle verwirft die Überlagerung: Der Speicher ist wie zuvor.
- Ein Probelauf führt denselben Code über der Überlagerung aus und verwirft sie. Er meldet daher genau, was ein echter Lauf tut.
- `atomically(f)` bietet einem Zulieferer dasselbe: Alles, was `f` schreibt, landet gemeinsam; ein Aufruf darin schließt sich der äußeren Transaktion an.

## 4. Ein Asset schreiben

- `put_asset` validiert jeden Identitätsschlüssel.
- Ein neues Asset wird geschrieben und erhält ein Ereignis `created`.
- Ein bekanntes Asset wird zusammengeführt: Sichtungen, Aliasse, der Name, die Klasse und die Facetten (die neueren Werte gewinnen).
- Eine Sichtung, die nicht älter als die letzte des Assets ist, frischt die Tags und Metadaten des Assets auf; eine ältere Sichtung (eine migrierte Historie, ein später Import) ist nur Herkunftsnachweis.
- Tags, `key=value`: Die Werte der Sichtung ersetzen die gespeicherten Werte dieses Schlüssels.
- Tags, `key=` (kein Wert): Der Schlüssel wird entfernt — die Sichtung sagt, dass das Asset nichts davon hat.
- Tags, einfach (ohne `=`): werden hinzugefügt; ein einfaches Tag wird nie durch eine Sichtung entfernt.
- Tags, deren Schlüssel die Sichtung nicht nennt, bleiben: Was eine andere Quelle oder eine Person über das Asset gesagt hat, gehört ihr.
- Metadaten desselben Typs: Jedes Feld, das die Sichtung nennt (nicht null, kein leerer Text, keine leere Liste oder Map), überschreibt das gespeicherte; ein Feld, das sie nicht nennt, bleibt; ein Beutel (`other`) wird Schlüssel für Schlüssel aufgefrischt.
- Metadaten eines anderen Typs ändern nichts: Was ein Asset ist, folgt keiner späteren Sichtung.
- Eine Sichtung, die den Namen, die Klasse, ein Tag, ein Metadatenfeld oder eine Facette ändert, hängt EIN Ereignis `refreshed` an, das jede Änderung nennt (`tags.added`, `tags.removed`, `meta.<field>.from|to`, `name`, `class`, `facets`: die Facetten, deren Werte sich änderten); eine Sichtung, die sagt, was das Asset bereits sagt, hängt keines an.
- Eine Sichtung, die den Primärschlüssel des gespeicherten Assets als Alias nennt und einen anderen Primärschlüssel mitbringt, verschiebt das Asset auf diesen Schlüssel: Der alte Schlüssel wird ein Alias, ein Ereignis `rekeyed` nennt beide Schlüssel, und die Sichtung frischt Tags und Metadaten auf wie jede Sichtung.
- Ein verschobenes Asset behält seine ID, seine Ereignisse, seine Beziehungen, seinen CI-Datensatz und seinen Register-Datensatz.
- Ein Schlüssel, der bereits ein anderes Asset benennt, verschiebt nichts; zwei Assets zu vereinen ist `merge`.
- Jeder Schreibvorgang frischt den Identitätsindex für den Primärschlüssel und jeden Alias auf.
- Jeder Schreibvorgang legt den CI-Datensatz an oder aktualisiert ihn und behält dabei seinen erfassten Status.
- Jeder Schreibvorgang übernimmt einen Register-Datensatz nur, wenn es keinen gibt.
- Jeder Schreibvorgang durchläuft zuerst DEN WÄCHTER (Abschnitt 5a).
- Eine neue Beziehung hängt an beide Assets ein Ereignis `related` an; eine weitere Sichtung derselben Beziehung ist nur Herkunft.
- Eine entfernte Beziehung hängt an beide Assets ein Ereignis `unrelated` an.
- `delete_asset` nimmt das Asset AUSSER DIENST: sein Datensatz, seine Schlüssel, Beziehungen, sein CI-Datensatz und sein Registerdatensatz gehen, ein Ereignis `retired` wird angehängt, und seine Ereignisse und Zustände bleiben.

## 4a. Das Protokoll und die Gegenwart

- Jedes angehängte Ereignis behält unter demselben Schlüssel in `uasm.states` das Asset, wie das Ereignis es hinterließ; `null`, sobald das Asset außer Dienst genommen oder in ein anderes aufgegangen ist.
- Die Gegenwart eines Assets ist der Zustand, den sein letztes Ereignis hinterließ; der gespeicherte Datensatz ist dieser Zustand plus die Sichtungen (`provenance`, `first_seen`, `last_seen`), die Herkunft und kein Ereignis sind.
- `verify_asset(id)` vergleicht den gespeicherten Datensatz mit dem letzten Zustand, ohne die Sichtungen, und antwortet `agrees`, `drift` (ein Schreiben, das kein Ereignis hinterließ, mit den Feldern) oder `unrecorded` (Ereignisse, geschrieben, bevor das Protokoll Zustände behielt).
- DAS SIEGEL: Jedes Ereignis trägt `prev`, den SHA-256 des vorigen Ereignisses des Assets, wie es gespeichert ist, und `state`, den SHA-256 des Zustands, den es hinterließ; `verify_history(id)` rechnet beide und die Folge nach und antwortet `intact`, `broken` (was gebrochen ist) oder `unsealed`.
- `aoex asum verify asset --id ID | --all true` führt es für ein Asset oder für jedes Asset aus, das das Protokoll kennt, auch außer Dienst genommene und aufgegangene; eine Abweichung ist eine Warnung (`ASUM1041W`) und der Exit-Code 1.

## 4a2. Abfragen und die Vergangenheit

- `query(filters, at)`: die Assets von heute oder von `register_at(at)`, auf die jeder `Filter` (`PATH OP VALUE` über das JSON des Assets und die Attribute seiner Klasse) zutrifft (`lib/stor/src/query.rs`).
- `register_at(at)`: je Asset, das das Protokoll kennt, der Zustand seines letzten Ereignisses bis `at`; ein Zustand `null` (außer Dienst, aufgegangen) lässt es weg; ein Asset, dessen damalige Ereignisse geschrieben wurden, bevor das Protokoll Zustände behielt, wird nicht beantwortet.
- Eine übernommene Historie behält die Daten, die aspm aufgezeichnet hat; der Zustand bei einem solchen Ereignis ist das Asset, wie die Übernahme es schrieb.
- `register_diff(from, to)`: die Assets, die zwischen den beiden Registern hinzukamen, entfielen und sich änderten (`differing_fields`, ohne Sichtungen).

## 4b. Registerereignisse nach außen

- Ein Abonnement (`uasm.documents`, Art `subscription`): der Name, die gewünschten Ereignisse (`*` = alle), das Ziel (`http(s)://…`, `wfen:<command>`, `file:<path>`), die Variable, die seinen Signaturschlüssel nennt, wer es wann festgelegt hat.
- `append_event` stellt das Ereignis für jedes Abonnement, das es will, in den Ausgang (`uasm.documents`, Art `outbox`, Schlüssel: Zeit ‖ Asset ‖ Folge ‖ Abonnement), in der Transaktion der Änderung: Was im Ausgang steht, ist festgeschrieben, ein Probelauf stellt nichts ein.
- Die CLI stellt den Ausgang nach dem Commit eines ändernden Kommandos zu und bei `deliver events`; ein zugestelltes Ereignis verlässt den Ausgang (`delivered`), ein fehlgeschlagenes bleibt mit seinen Versuchen und dem letzten Fehler (`undelivered`); nach `MAX_ATTEMPTS` (10) bleibt es liegen und wird nicht mehr versucht.
- Die HTTP-Zustellung ist die von fndn-http: https, oder http auf dem Loopback; signiert mit HMAC-SHA256 über `<timestamp>.<body>`, wenn ein Schlüssel genannt ist.
- Wer ein Abonnement löscht, löscht auch, was dafür im Ausgang steht.

## 5. Facetten

- `set_facet(id, kind, values, evidence)` führt ein JSON-Objekt in die Facette ein oder fügt die Facette hinzu.
- Ein leerer Wert (null, "", [], {}) überschreibt nie einen Wert.
- Der Beleg wird an die Belegliste der Facette angehängt; er nennt die Familie, den Zeitpunkt, die Konfidenz und, wo der Schreiber sie angegeben hat, die `source`-URI.
- Die zusammengeführte Facette muss sich in ihren Typ deserialisieren lassen, sonst wird der Schreibvorgang abgewiesen (`BadFacet`) und nichts ändert sich.
- Eine physische Facette, die eine Seriennummer nennt, gibt dem Asset `Serial{manufacturer or "unknown", serial}` als Alias.
- `gaps()` listet jedes Asset, dessen Klasse eine Facette oder ein Pflichtattribut erwartet, die ihm fehlen (`lacks(asset)`).

## 5e. Klassen des Bestands und Attribute

- Eine Klasse des Bestands ist ein Dokument des Registers (`uasm.documents`, Art `class`, die Kennung ihr Code): Code, Titel, die erwarteten Facetten, die Attribute (Name, Typ `text`·`number`·`bool`·`date`, Pflicht), wer sie wann festgelegt hat.
- `all_classes()` antwortet mit dem eingebauten Katalog (`origin` `builtin`) und den Klassen des Bestands (`origin` `estate`); `class(code)` nimmt zuerst die des Bestands.
- `define_class` weist einen eingebauten Code ab, einen Code, der nicht aus Kleinbuchstaben, Ziffern und `-` besteht, und ein doppelt genanntes Attribut; eine Klasse erneut festzulegen ersetzt sie.
- `delete_class` weist eine eingebaute Klasse ab und eine Klasse, zu der ein Asset gehört.
- Die Attributwerte eines Assets sind sein Datensatz `attributes`/`values` (`uasm.records`); `set_attributes` weist ein Attribut ab, das seine Klasse nicht nennt, und einen Wert, der nicht vom Typ des Attributs ist, schreibt alles oder nichts und hängt ein Ereignis `attributes-set` an.
- `lacks(asset)`: die Facetten, die die Klasse erwartet und die dem Asset fehlen, und die Pflichtattribute ohne Wert.

## 5f. Orte

- Ein Ort ist ein Dokument des Registers (`uasm.documents`, Art `place`, die Kennung sein Code in Kleinbuchstaben): Code, Name, Art (Standort, Gebäude, Etage, Raum, Zone), der Ort, in dem er liegt, Koordinaten, Aliasse (`lib/stor/src/places.rs`).
- Die Arten sind geordnet; ein Ort liegt nur in einem Ort einer weiteren Art, die Hierarchie hat also keinen Kreis.
- Das Asset behält einen Wert, `physical.place`; welchen Ort er nennt, wird beim Lesen gefunden, über Code oder Alias. Ein Zulieferer schreibt also, was er immer schrieb, und einen Ort festzulegen bewegt kein Asset.
- Die Standorte von plnt und die Standorte und Räume von asim bleiben, wo sie sind; ein Alias sagt, dass einer davon dieser Ort ist. Zwischen den Registern werden keine Daten kopiert.
- `import_cobie` (`lib/stor/src/cobie.rs`) liest die Übergabe eines Gebäudes: Liegenschaft, Etagen und Räume werden Orte, Typen Modelle, Komponenten Assets, alles in einer Vorschau, eine abgewiesene Zeile hinterlässt also nichts. Die CLI liest die Tabellen (`usrl_lib::sheet`), die Bibliothek nimmt Textzeilen.

## 5a. Der Wächter: Kein Zulieferer überschreibt die Stammfelder einer anderen Familie

- `put_asset` wendet ihn auf jeden Zulieferer an (Ingest, aspm, plnt, asim, eine Migration, Discovery); `put_asset_fed(asset, feed)` ist derselbe Schreibvorgang mit dem, was ein Zulieferer über das Asset hinaus sagt (sein Kollektor, die Quellen pro Feld, die Felder, von denen er weiß, dass er sie geschrieben hat).
- BEWACHT: `physical.manufacturer`, `model`, `serial`, `place`, `mass_kg` — was ein Asset ist und wo es ist.
- Ein eingehender Wert, der sich von einem gespeicherten unterscheidet, wird zurückgehalten, wenn der gespeicherte einer anderen Familie gehört: Der Schreiber-Datensatz des Felds (Disziplin `facet-writer`, Schlüssel `<facet>.<field>`: die Familien, der Wert, der Zeitpunkt, die Quelle) nennt keine der Familien des Zulieferers; ohne Schreiber-Datensatz nennt der Beleg der gespeicherten Facette eine Familie, die der Zulieferer nicht ist.
- Die Familien des Zulieferers sind die Familien im Beleg der eingehenden Facette.
- Ein zurückgehaltener Wert: Der gespeicherte Wert bleibt; es entstehen der Prüf-Datensatz (Disziplin `review`, Schlüssel `<facet>.<field>`: der gespeicherte Wert und seine Familien, der eingehende Wert mit seinen Familien, Quelle, Konfidenz und Kollektor, `state` open) und ein Ereignis `facet-conflict` — das Ereignis einmal pro Wert, solange die Prüfung offen ist.
- Ein Wert, den eine Person gegen genau diesen eingehenden Wert behalten hat, wird erneut ohne neue Prüfung zurückgehalten.
- `reviews(all)` listet die Warteschlange (auch die Datensätze der früheren Disziplin `disc-review` von Discovery); `decide_review(asset, field, take, by)` übernimmt den eingehenden Wert (geschrieben mit der Belegfamilie `review`) oder behält den gespeicherten und hängt ein Ereignis `facet-review-decided` an.
- Jeder Schreibvorgang, der ein bewachtes Feld setzt (`put_asset`, `set_facet`), aktualisiert dessen Schreiber-Datensatz; das `set facet` einer Person wird nie zurückgehalten.
- Messwerte (`power_w`, `meters`) und jedes andere Feld werden nicht bewacht: Der neueste gewinnt.

## 5b. Regeln: was zwei Assets zu einem macht, wessen Wort zählt

- `rules.rs` führt einen Regelsatz für den Bestand (`rules()`, `set_rules()`; ein Dokument von `uasm.documents`); `aoex asim import rules` setzt ihn als Ganzes, `define identification-rule`, `delete identification-rule` und `set authority` ändern einen Teil davon.
- IDENTIFY: Jede Regel nennt Schlüssel (serial, fqdn, mac, ip, wwn, guid, cloud, name, class, manufacturer, model, place); zwei Assets, die für jeden Schlüssel einer Regel einen Wert teilen, sind eines.
- Eine Regel kann für eine Klasse gelten (beide Assets gehören zu ihr) und hat eine Priorität (die niedrigste zuerst; 100, wenn keine genannt ist).
- `verdict(a, b)`: Die erste Regel nach Priorität, die für beide gilt und auf beiden Seiten einen Wert für jeden Schlüssel findet, entscheidet — ein Asset, wenn die Werte übereinstimmen, zwei, wenn sie sich unterscheiden; eine spätere Regel wird nicht gefragt.
- Eine Regel nur aus class, manufacturer, model oder place wird abgewiesen: Sie würde Fremde verbinden.
- `ignore` listet Werte, die nichts aussagen, etwa eine Seriennummer, die der Hersteller nie ausgefüllt hat.
- PRECEDENCE: pro bewachtem Feld, oder `*`, die Familien in Reihenfolge, die stärkste zuerst. Zwischen zwei Familien, die sie nennt, wird der Wert der stärkeren behalten oder geschrieben, und keine Prüfung wird eröffnet. Eine Familie, die sie nicht nennt, wird zurückgehalten und geprüft wie ohne die Regel.
- Eine Reihenfolge darf `*` nennen: jede Familie, die sie nicht nennt, an dieser Stelle.
- AUTHORITY (`set_authority(facet, source)`): die Reihenfolge `[source, *]` für jedes genannte Feld — eine Quelle vor jeder anderen; `none` nimmt die Reihenfolge weg.
- Die Quelle `manual` ist, was Menschen schreiben: die Familien `asum` (`set facet` ohne eigene Familie) und `review` (eine entschiedene Prüfung).
- Ohne Regeln hat der Bestand die eine Identify-Regel `serial` und keine Rangfolge.

## 5c. End-of-Life-Daten

- `eol.rs` führt die Feeds, die der Bestand importiert (ein Dokument pro Feed): Hersteller, Produkt oder Modell, Version, Ende des Vertriebs, des Supports, der Lebensdauer. Keiner wird mit dem Produkt ausgeliefert.
- Ein Feed ersetzt, was er zuvor gebracht hat; eine Datei mit einer unlesbaren Zeile wird ganz abgewiesen.
- `judge()` hält Dinge gegen die Feeds: Die genaueste Version entscheidet; ohne Eintrag ist die Antwort `unknown`, nie `supported`.
- `eol_things()` liefert die Hardware, die das Register kennt, nach Hersteller und Modell; ein ausgesondertes Asset bleibt außen vor.

## 5d. Service-Karten

- `servicemap.rs` führt eine Karte pro Service: ihren Einstieg, wer für sie verantwortlich ist, ihre Mitglieder, die Verbindungen zwischen ihnen und die Änderungen.
- Die Mitglieder folgen `DependsOn` von einem Listener aus und `HostedOn` zu dessen Host, bis zu `hops` Ebenen.
- Eine Verbindung, die Discovery keinem Prozess zuordnen konnte, gehört dem Host: gezählt als `unattributed` und nur mit `host_connections` verfolgt (`host-depends-on`).
- Eine Verbindung, die `days` Tage nicht gesehen wurde, ist keine Abhängigkeit mehr; wo ein Listener läuft, altert nicht.
- `refresh_service_map` liest die Verbindungen erneut und sagt, was hinzukam und was wegfiel.
- `service_candidates()` listet die Listener, die von etwas abhängen, von denen kein Listener abhängt und die keine Karte hat.

## 6. Zusammenführung

- `merge_by_rules(dry_run)` gruppiert die Assets, die die Identify-Regeln zu einem machen, transitiv; `merge_by_serial` ist dasselbe allein nach Seriennummer.
- Zwei Assets, die ein Merkmal teilen, werden nur vereint, wenn das Urteil der Regeln sagt, dass sie eines sind; jede Gruppe nennt die Regel, die sie vereint hat.
- `merge_preview(rules)` berechnet auf einer Vorschau die Gruppen, die ein Regelsatz bilden würde; nichts wird geschrieben.
- In jeder Gruppe behält das Asset mit dem frühesten `first_seen` (bei Gleichstand die niedrigste ID) seine ID.
- `merge_into(primary, secondary)` übernimmt Schlüssel, Sichtungen, Tags, Klasse (wenn das primäre keine hat) und Facetten des sekundären (die Werte des primären gewinnen).
- Jedes Feld, in dem beide einen unterschiedlichen Wert hielten, wird als Konflikt zurückgegeben.
- Beziehungen werden umgehängt; die Schlüssel des sekundären lösen auf das primäre auf.
- Der Rohdatensatz, der CI-Datensatz und der Register-Datensatz des sekundären entfallen; seine Ereignisse bleiben.
- Die Zulieferer-Datensätze des sekundären wandern zum primären; ein Datensatz, den das primäre unter derselben Disziplin und demselben Schlüssel bereits hält, bleibt, und die Kollision ist ein Konflikt.
- Das primäre erhält ein Ereignis `merged`, das sekundäre ein Ereignis `merged-into`.

## 6a. Trennen

- `split(id, keys, commit)` nimmt Schlüssel von einem Asset; jeder Schlüssel muss einer seiner Aliasse sein, sein Primärschlüssel bleibt.
- Das Asset, das ein Ereignis `merged` von `id` mit einem der Schlüssel aufgenommen hat und das nicht mehr im Register ist, kommt in seinem Zustand vor seinem Ereignis `merged-into` zurück, nur mit den genannten Schlüsseln; seine Kennung und seine Ereignisse gehen weiter.
- Sonst ergeben die Schlüssel ein neues Asset: der erste Schlüssel als Primärschlüssel, Art, Metadaten und Klasse des Assets, eine Sichtung `manual`.
- Die Schlüssel verlassen das Asset, und sein Identitätsindex zeigt für sie auf das neue; das Asset behält seine Facetten, Datensätze und Beziehungen.
- Ereignisse: `split` am Asset (`into`, `keys`), `split-from` am anderen (`from`, `keys`, `restored`); `commit = false` ist ein Probelauf in derselben Vorschau.

## 6b. Abgleich

- `reconcile(dry_run)` (`reconcile.rs`) läuft in einer Schreibtransaktion, oder für einen Probelauf auf einer Vorschau.
- Es gruppiert und vereint die Assets wie `merge_by_rules`.
- Vor jeder Vereinigung liest es jedes bewachte Feld der Mitglieder der Gruppe mit seinen Schreibern (der Schreiberdatensatz, sonst der Nachweis der Facette); der Wert des Mitglieds, das die Rangfolge zuerst nennt, ersetzt den des behaltenen Assets, geschrieben mit dem Nachweis seiner stärksten Familie.
- Jeder solche Wert ist eine `Decision` (Feld, behalten und von wem, verworfen und von wem, `merge`) und ein Ereignis `authority-decided` am behaltenen Asset; das Feld verlässt die Konflikte der Gruppe und kommt in ihre Zeilen `authority`.
- Dann wird jede offene Prüfung entschieden, die die Rangfolge entscheidet: der eingehende Wert übernommen (geschrieben mit der Familie des Zulieferers) oder der gespeicherte behalten; die Prüfung nennt das Konto, es folgen ein Ereignis `facet-review-decided` und ein Ereignis `authority-decided`.
- Eine Prüfung, die die Rangfolge nicht entscheidet, bleibt offen (`open_reviews`).
## 7. Migration

### Aus aspm

- Die Quelle ist die Registerdatei von aspm (`$AO_DATA/aspm/live/register.json`).
- Sie wird mit asums eigenen serde-Structs gelesen, die `Asset`, `Event` und `State` von aspm spiegeln; asum hängt nicht von aspm ab.
- Was die Structs nicht benennen — ein weiteres Feld, ein weiteres Ereignis —, wird unverändert mitgeführt.
- Jedes aspm-Asset wird zu einem Asset mit dem Primärschlüssel `Code{aspm, code}`.
- Eine Seriennummer wird zum Alias `Serial{manufacturer, serial}`.
- Der Hersteller ist das Feld des Assets, sonst sein Attribut `manufacturer`, sonst der Namespace `unknown`.
- Die Klasse ist die Klasse von aspm.
- Die physische Facette hält Hersteller und Modell (die Felder, sonst die gleichnamigen Attribute), die Seriennummer und den Ort; die Zähler sind leer.
- Die Ereignisse von aspm werden der Reihe nach kopiert, Familie `aspm`, jedes mit seinem eigenen Datum.
- Ein Ereignis `migrated` hält die Verwaltungsfelder fest: Eigentümer, Kosten (kleinste Währungseinheit), Lebensdauer, Lieferant, Zustand, Kritikalität, Hersteller, Modell, Attribute.
- Der Datensatz von aspm (`aspm`/Code: das Asset ohne seine Ereignisse) wird neben das Asset geschrieben, und jedes aspm-Ereignis trägt `code` und `n`, damit aspm das Register zurücklesen kann.
- Das Konto eines Ereignisses (`by`) ist das, das aspm erfasst hat; ein Ereignis, das aspm ohne Konto erfasst hat, hat keines, gleich wer die Migration ausführt.
- Ein aspm-Asset, das seinen Code nicht wiederholt, wird über seinen Schlüssel in der Registerdatei benannt.

#### Ein weiterer Lauf aus aspm

- aspm behält sein Register und arbeitet darin weiter; ein weiterer Lauf bringt die zuvor übernommenen Assets auf den aktuellen Stand.
- Das Asset wird über seinen Schlüssel `Code{aspm, code}` gefunden, auch wo eine Zusammenführung es zum Teil eines anderen Assets gemacht hat.
- Ein Asset, dessen gespeicherter Datensatz `aspm`/Code dem entspricht, was aspm jetzt sagt, und dessen Ereignisse der Speicher alle hält, ist `already_present`: Nichts davon wird geschrieben.
- Jedes andere Asset, das der Speicher hält, ist `would_update` in einem Probelauf und `updated` in einem echten Lauf.
- Die Ereignisse, die der Speicher hält, werden über ihr `n` gezählt; nur die Ereignisse danach werden angehängt, jedes mit seinem `code`, seinem `n` und seinem Konto.
- Ein Ereignis, das der Speicher hält, wird nie erneut geschrieben und nie geändert.
- Der Datensatz von aspm wird durch das ersetzt, was aspm jetzt sagt.
- Name und Klasse folgen dort, wo der Speicher noch sagt, was aspm beim letzten Lauf gesagt hat; mit der Klasse geht die daraus abgeleitete Art.
- Ein Name oder eine Klasse, die eine andere Familie gesetzt hat, bleibt; der Lauf meldet dies als Konflikt, wenn aspm seinen eigenen Wert ändert.
- Die Attribute (die Metadaten des Assets) folgen dort, wo der Speicher noch die von aspm hält.
- Die Stammfelder der physischen Facette (Hersteller, Modell, Seriennummer, Ort) durchlaufen den Wächter aus Abschnitt 5a mit aspm als Zulieferer.
- Ein gespeicherter Stammwert gehört aspm, wo er dem entspricht, was aspm beim letzten Lauf gesagt hat: Der neue Wert ersetzt ihn, und ein Wert, den aspm zurückgenommen hat, wird geleert.
- Ein Stammwert, den eine andere Familie geschrieben hat, bleibt; der Wert von aspm wird als Prüfung eingereiht, und der Lauf meldet ihn als Konflikt.
- Eine geänderte Seriennummer oder ein geänderter Hersteller macht das neue `Serial{manufacturer, serial}` zu einem Alias; das frühere bleibt ein Alias.
- Ein Asset, das bereits unter der neuen Seriennummer im Speicher liegt, wird wie bei einem ersten Lauf zusammengeführt.
- Jede andere Facette, Masse, Leistung und Zähler der physischen Facette, die Belege, Schlüssel, Sichtungen, Tags, Beziehungen, Datensätze anderer Familien und alle Ereignisse bleiben, wie sie sind.
- Ein Ereignis `refreshed` (Familie `asum`) nennt jedes geänderte Feld mit seinem Wert davor und danach (`changed.name`, `changed.class`, `changed.attrs`, `changed.physical.<field>`); ein Lauf, der nur Ereignisse anhängt und den Datensatz ersetzt, hängt keines an.
- Eine Quelle, die weniger Ereignisse eines Assets hält als der Speicher, wird als Konflikt gemeldet; kein Ereignis wird entfernt.
- Der Probelauf nimmt denselben Weg über eine Staging-Sicht und meldet, was der echte Lauf tut.
- Ein Asset ist so aktuell wie das letzte `migrate --from aspm --real true`; asum startet selbst keinen Lauf. Der ausgelieferte Auslöser `specs/example/triggers/aspm-follow.yaml` startet einen nach jedem Schreiben des Registers von aspm ([schedules](schedules.md)).

### Aus asim

- Die Quelle ist der Speicher von asim (`$AO_DATA/asim/asim.redb`).
- Die Quelldatei wird in ein temporäres Verzeichnis kopiert und die Kopie geöffnet: redb kann beim Öffnen schreiben, und die Quelle darf sich nicht ändern.
- Assets behalten ihre `AssetId`.
- Die Klasse wird aus der alten Art gesetzt (`class_for_kind`), nur wenn das Asset keine hat.
- Die Facetten werden aus der alten Art gesetzt (`Facets::implied_by_kind`, Belegfamilie `asim`, Konfidenz 0.5), nur wenn das Asset keine hat.
- Der CI-Datensatz (mit seinem Status) und der Register-Datensatz (mit seinem Lebenszyklus und seiner Spur) werden übernommen.
- Beziehungen werden kopiert und dorthin umgehängt, wo ihre Endpunkte nach Zusammenführungen liegen.
- Ein Asset, dessen ID oder Primärschlüssel bereits im Speicher liegt, ist `already_present`.
- Die SAM- und DCIM-Daten des asim-Speichers werden nicht kopiert.

### Beide

- Ein ankommendes Asset mit einer Identität, die der Speicher bereits hält, wird mit dem gespeicherten Asset zusammengeführt; wie bei `merge` behält das am längsten bekannte seine ID.
- Ein aspm-Asset ist seit seinem Anschaffungsdatum bekannt: Dieses Datum ist seine erste Sichtung.
- Der Bericht: `read`, `would_write`, `written`, `already_present`, die Beziehungszahlen, `merged` (asset, into, by) und `conflicts`.

## 8. Die CLI

- Jeder Aufruf geht zuerst durch den gemeinsamen Familien-Router (`command_spec::router::Family`); ein kompiliertes Kommando kommt zu clap zurück.
- Ein änderndes Kommando (etwa `ingest`, `set facet`, `define class`, `import assets`; `merge`, `split` und `reconcile` mit `--dry-run false`; `migrate` mit `--real true`) fragt die Konten-Ebene nach seinem Aufrufer (`cli/src/accounts.rs`).
- Die Ereignisse, die ein änderndes Kommando schreibt, nennen das Konto (`by`).
- Ein lesendes Kommando auf einem nicht vorhandenen Speicher liest einen leeren Speicher und legt die Datei nicht an.
- Jedes Ergebnis und jede Abweisung ist eine katalogisierte Meldung; der Katalog steckt im Binary.
- Standardmäßig JSON auf stdout; `--output text` für eine lesbare Zeile pro Zeile der Ausgabe.

## Diagramme

- Jedes Bild unten wird von `aoex diag` aus einer Quelle erzeugt, die AO hält — nie von Hand gezeichnet; `aoex diag export --docs` auf dieser Seite zeichnet sie neu, und die Flotten-Gate-Prüfung check-doc-diagrams schlägt bei einem veralteten Bild fehl.
- Die Begriffe: Ein DAG (gerichteter azyklischer Graph) hat Pfeile in eine Richtung und keinen Pfad, der zurückkommt — eine Karte, eine Build-Reihenfolge, eine Kette; ein DG (gerichteter Graph) darf einen haben — die Bedarfe der Familien, ein Netzwerk, ein Zustandsautomat.

- Als UML-Komponente: was sie nutzt, wer sie nutzt, die Daemons, die sie ausliefert.

<!-- diag:view uml_component_asum -->
![UML: asum — Komponenten](../diagrams/types/uml_component_asum.svg)
