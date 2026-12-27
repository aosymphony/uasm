---
kind: reference
topic: scripts
---

# ASUM scripts

*The shell entry point of AO Universal Asset Management. The commands themselves are in [`commands.md`](commands.md).*

## The entry point

- `scripts/aoex.sh` delegates every command to the fleet driver: [the entry point](../../../ao/docs/md/scripts.md#the-entry-point).

```sh
aoex sdlc run example --family asum --name one-register     # run one
```

- The host install lays down `bin man scripts specs docs test example` (`INSTALL_STEPS` in `specs/deploy/host/repo.conf`).

## The shell forms of the cards

- `scripts/wf/base/<command>.sh` and `scripts/wf/atomic/<command>.<object>.sh` — one standalone shell form per card of `specs/run/wf/`: the compiled command as plain shell, for a host without the workflow engine.
- How the shell forms are made and run, and the policy scripts every family has: [the shell forms of the cards](../../../ao/docs/md/scripts.md#the-shell-forms-of-the-cards-in-every-family).

## The example

- `specs/example/wf/one-register.yaml` — a runnable workflow in a throwaway store: aspm's register taken in (`migrate`), a discovered CT console ingested, both joined by their serial (`merge`), the scanner's gaps shown (`show`, `list --gaps`), the store counted (`stats`).
- Its fixtures: `specs/example/fixtures/aspm-assets.json`, `specs/example/fixtures/ct-console.json`.

## No provisioning scripts

- Generators and provisioning scripts, the same in every family: [the fleet's rule](../../../ao/docs/md/scripts.md#generators-and-provisioning-scripts-in-every-family).
