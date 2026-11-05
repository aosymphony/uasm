# UASM examples

What ships under `specs/example`: the product, small enough to read.
Each example is a runnable workflow that builds a register of its own in a throwaway store.

| example | what it shows |
|---------|---------------|
| `one-register` | pasm's register taken in, a discovered device ingested, both joined by their serial, the gaps of the scanner's class |

Run them with the family's own entry point:

```
scripts/aoex.sh uasm example --list          # the catalogue
scripts/aoex.sh uasm example one-register    # one of them
```

## The one idea

- An asset is anything of value; the register has no physical/ICT split.
- What an asset is made of is its facets; what it is called is its class.
- The serial joins what a nameplate says with what discovery reads.
