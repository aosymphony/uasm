# asum — one command each

A base op IMPLEMENTS one command: `aoex asum <command>`, named for
the command path hyphenated. It calls the command; it does not call
itself.

A card that composes several commands says so in its steps. The split
is the definition, not a convenience: `check-wf-templates` validates each
task's command against the CLI spec, so a workflow naming a command that
does not exist fails the gate.
