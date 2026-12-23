---
kind: reference
topic: plans
translated_from: {source: md/plans.md, sha256: 126a7aeb92104e0a34a166e8df218415b0bc91879c448eb69edbfcb5661258be, lang: de}
---

# ASUM-Pläne

*Was AO Universal Asset Management ausführen wird und wann — so, wie die Workflow-Engine es plant. ASUM liefert keinen eigenen Plan mit; seine geplanten Ingests und Merges stehen mit denen aller anderen Familien im Plan der Engine ([`wfen/docs/md/plans.md`](../../../wfen/docs/md/plans.md)).*

## Der Plan

- Jeder geplante Lauf: das Kommando (`asum ingest`, `asum merge`), sein geplanter Start, sein erwartetes Ende (aus den Läufen davor), die Ressourcen, die er bucht.
- `aoex wfen plan`, was ein geplanter Lauf zeigt, und die Plans-Fenster: [der Plan](../../../ao/docs/md/plans.md#the-plan).

## Projekte

- Die Verzeichnisse von aspm und asim in das eine Verzeichnis zu überführen ist ein **Projekt**: seine Familien (`asum`, `aspm`, `asim`), ein Start, ein Ende und seine Meilensteine.
- Seine automatisierten Schritte sind ASUM-Kommandos: `migrate --from aspm` und `migrate --from asim` als Probeläufe, dann mit `--real true`, dann `merge`, dann `list --gaps true`.
- Seine manuellen Schritte — „den Bericht des Probelaufs lesen“, „die Merge-Konflikte auflösen“ — sind `work:`-Schritte, die in `ao-proj` geplant werden und auf der Workflow-Engine laufen ([`proj/docs/md/commands.md`](../../../../cl/proj/docs/md/commands.md)).

## Die Lücken

- `aoex asum list --gaps true` listet jedes Asset, dem eine Facette fehlt, die seine Klasse erwartet: die eigene Aufgabenliste des Verzeichnisses.
- `aoex asum set facet` schließt eine Lücke; wer das tut und bis wann, ist manuelle Arbeit eines Projekts, kein ASUM-Objekt.
