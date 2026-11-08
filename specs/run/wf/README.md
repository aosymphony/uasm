# uasm — workflow templates

One yaml per workflow, run by name:

    scripts/aoex.sh run <workflow>

Filed by what they are, not by who calls them:

| dir | rule |
|---|---|
| `base/` | a BASE OP — one of the family's own elementary commands, the workflow implementation of a single verb |
| — | the compound (derived) ops — ladders built from other ops — are filed in `base/` beside the elementary ones; a card's steps say which it is |

The category is not part of the call, so moving a workflow between them
changes nothing for callers.
