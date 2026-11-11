---
kind: analysis
topic: promises
area: common
---

# Universal Asset Management — the promise ledger

Every value, proposition and maxim of the uasm manifesto, held against the code.

| no | promise | state | evidence | the work that keeps it |
|---|---|---|---|---|
| V1 | **One register** over a register per department | kept | `lib/stor/src/lib.rs: struct UasmStore` is the one store; pasm writes into it (`ao-pasm/lib/core/src/store.rs`), iasm's store is a re-export (`ao-iasm/lib/stor-prs/src/lib.rs: pub use uasm_stor::*`), discovery writes through it (`ao-disc/lib/core/store/src/lib.rs`) | — |
| V2 | **Facets with evidence** over categories by assumption | kept | `lib/stor/src/facets.rs: fn UasmStore::set_facet` records a `FacetEvidence` on every facet write; classes name expected facets instead of exclusive kinds (`ao-fndn/lib/asset-model/entity/src/facet.rs: struct AssetClass`); test `a_facet_is_added_then_merged_with_its_evidence` | — |
| V3 | **The event appended** over the record overwritten | partly kept | the event log is append-only (`lib/stor/src/events.rs: fn append_event`, test `events_append_in_order_and_are_never_rewritten`); but the stored asset is overwritten in place (`lib/stor/src/lib.rs: fn put_asset` → `write_asset`), and a re-sighting, a rename, a class change by ingest and every relationship write leave no event | every write to the asset and its relationships as an appended event, the stored asset a projection of the log |
| V4 | **A gap shown** over a gap filled by guess | kept | `lib/stor/src/facets.rs: fn gaps`, `fn gaps_of`; `aoex uasm list --gaps true`; test `gaps_name_the_facets_a_class_expects`; scenario `specs/test/cli/wf/facets-and-gaps.yaml` | — |
| 1 | An asset is anything of value to the organization. | kept | `ao-fndn/lib/asset-model/entity/src/facet.rs: fn builtin_classes` (pump to SaaS subscription), estates add their own classes; one `Asset` type for all | — |
| 1.1 | A pump, a vehicle, a scanner, a server, a VM and a subscription are all assets. | kept | `ao-fndn/lib/asset-model/entity/src/facet.rs: fn builtin_classes` — `pump`, `vehicle`, `ct-scanner`, `server`, `vm`, `saas-subscription` | — |
| 1.2 | The register knows no split between the physical and the digital. | kept | one store and one `Asset` with facets (`FacetKind::Physical` beside `Compute`, `Software`, `Data`); scenario `specs/test/cli/wf/pasm-and-discovery.yaml` holds pasm's physical assets and discovered hosts in one register | — |
| 2 | What an asset is made of is its facets. | kept | `ao-fndn/lib/asset-model/entity/src/facet.rs: enum FacetKind` (Physical, Compute, Software, Connectivity, Data, Autonomy); `lib/stor/src/facets.rs: fn set_facet`; `aoex uasm facet set` | — |
| 2.1 | An asset carries only the facets there is evidence for. | kept | a facet is added only by a write carrying `FacetEvidence` (`lib/stor/src/facets.rs: fn set_facet_in`); fndn test `an_asset_carries_only_its_facets` | — |
| 2.11 | An absent facet means "not known to have it", never "has none". | kept | an absent facet is reported as a gap to close (`lib/stor/src/facets.rs: fn gaps_of`), never stored as a negative; `lib/stor/src/facets.rs: fn merge_json` never lets an empty value overwrite | — |
| 2.2 | Every facet says who wrote it, when, and how sure it was. | kept | `ao-fndn/lib/asset-model/entity/src/facet.rs: struct FacetEvidence` (`family`, `at`, `confidence`), appended to the facet's `evidence` list by `fn set_facet_in` | — |
| 2.3 | What a class expects and an asset lacks is a gap, and the gap is shown. | kept | `lib/stor/src/facets.rs: struct AssetGap`, `fn gaps`; `aoex uasm list --gaps true`; scenario `specs/test/cli/wf/facets-and-gaps.yaml` | — |
| 3 | An asset has one identity, and many keys. | kept | `Asset.primary_identity` plus `aliases`, all indexed (`lib/stor/src/lib.rs`: the `iasp.identity` index, `fn asset_by_identity`); test `identity_lookup_query_traverse` | — |
| 3.1 | A register code is a key. A manufacturer's serial is a key. | kept | `lib/stor/src/lib.rs: fn by_code`, `fn by_serial`; `lib/stor/src/facets.rs: fn serial_key`; test `a_register_code_and_a_serial_find_the_asset` | — |
| 3.2 | Two records that share a serial are one asset; merging them keeps every key as an alias. | kept | `lib/stor/src/merge.rs: fn merge_by_serial`, `lib/stor/src/lib.rs: fn merge_into` (adds the secondary's primary identity and aliases); test `assets_sharing_a_serial_become_one`; scenario `specs/test/cli/wf/merge-by-serial.yaml` | — |
| 4 | Nothing in the register is edited or deleted. | partly kept | the event log is never edited (`lib/stor/src/events.rs`); but the asset record is edited in place (`fn put_asset`), deleted (`fn delete_asset`, test `delete_and_merge`), and a merge deletes the secondary's record (`fn merge_into`) | retire `delete_asset` for a `retired` event; keep the asset as a projection of its events so no record is edited |
| 4.1 | Every change is an event, appended. | partly kept | events for `created`, `facet-set`, `class-set`, `merged`, `merged-into`, `deleted` (`lib/stor/src/lib.rs`, `lib/stor/src/facets.rs`); no event for a re-sighting that changes name or class, nor for a relationship put or delete (`fn put_relationship`, `fn delete_relationship`) | an event for every write, relationships included |
| 4.2 | The present is what the events say; the history is the events themselves. | partly kept | the history is the events (`lib/stor/src/events.rs: fn events`, `fn history`; `aoex uasm show`); the present is a separately stored snapshot, not derived from the events | derive the stored asset from its event log (replay), with a check that the two agree |
| 5 | uasm owns the register and nothing else. | kept | `lib/stor` holds the register; the activities live elsewhere: `ao-pasm/lib/core/src/store.rs` (property), `ao-iasm/lib/stor-prs` (ICT), `ao-disc/lib/core/store` (discovery) | — |
| 5.1 | The property activities are pasm's, the ICT activities iasm's, discovery disc's. | kept | uasm's commands are only `ingest`, `show`, `list`, `facet`, `classes`, `merge`, `migrate`, `stats` (`cli/src/main.rs`); pasm, iasm and disc write through `UasmStore` | — |
| 5.2 | A product that needs an asset names it by its id or its code and keeps no copy. | kept | `ao-pasm/lib/core/src/store.rs`: a pasm asset is the uasm asset with key `Code{pasm, code}`, "not in a file of pasm's own"; `ao-iasm/lib/stor-prs/src/lib.rs` re-exports the uasm store | — |
| 6 | Every way into the register is an activity on the AO execution engines: migrate, ingest, set, merge. | kept | cards `specs/run/wf/base/migrate.yaml`, `ingest.yaml`, `facet.yaml` (`set`), `merge.yaml`; scenarios `migrate-pasm`, `migrate-iasm`, `register-ingest`, `merge-by-serial` under `specs/test/cli/wf/` | — |
| M1 | *Two registers of the same estate disagree, and each is believed by someone.* | kept | pasm's and iasm's registers migrate into the one (`lib/stor/src/migrate.rs: fn migrate_from_pasm`, `fn migrate_from_iasm`); tests `the_pasm_register_migrates_once_and_its_source_stays`, `the_iasm_store_migrates_with_its_ids_records_and_relationships` | — |
| M2 | *A serial number tells the truth that two departments could not agree on.* | kept | `lib/stor/src/merge.rs: fn merge_by_serial`; `lib/stor/src/migrate.rs` merges a pasm asset into the stored one by serial (test `a_pasm_asset_with_a_known_serial_merges_into_the_stored_one`) | — |
| M3 | *What was overwritten cannot be audited; it can only be regretted.* | partly kept | facet values are merged with their evidence kept and every facet write is an event; the asset record itself is still overwritten and deletable (`fn put_asset`, `fn delete_asset`) | the asset as a projection of an append-only log (see 4, 4.1, 4.2) |

kept 20 · partly kept 5 · not yet kept 0
