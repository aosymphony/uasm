//! Compile-time construction of the CLI surface from `specs/run/cli/cli.yaml`
//! (the single-source verb-workflow architecture): the shared codegen in
//! ao-clap parses the spec during compilation and generates
//! `surface_gen.rs` — WORKFLOW_VERBS + SURFACE + COMPILED_VERBS under the
//! implementation-kind rule (basic = compiled automatically). The binary
//! carries the knowledge, never the yaml; the spec itself is regenerated
//! from the clap tree by `gen-specs-cli`.

fn main() {
    command_spec::surface_gen::build_script("../specs/run/cli/cli.yaml", "surface_gen.rs");
}
