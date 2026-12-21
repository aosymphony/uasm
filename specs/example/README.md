# ASUM examples

What ships under `specs/example`: the product, small enough to read.
Each example is a runnable workflow that builds a register of its own in a throwaway store.

| example | what it shows |
|---------|---------------|
| `one-register` | aspm's register taken in, a discovered device ingested, both joined by their serial, the gaps of the scanner's class |
| `classes` | the built-in class catalogue: each class and the facets it expects, as JSON and as text lines |
| `set-policy-get-policy` | the parameters of `list` (`--gaps true`) stored as a named policy: a dry run, version 1, version 2, shown by `get policy` (all, by name, by name@version); a foreign flag and an unknown name refused |

Run them with the family's own entry point:

```
aoex sdlc run example --family asum --list-only true          # the catalogue
aoex sdlc run example --family asum --name one-register    # one of them
```

## The one idea

- An asset is anything of value; the register has no physical/ICT split.
- What an asset is made of is its facets; what it is called is its class.
- The serial joins what a nameplate says with what discovery reads.
