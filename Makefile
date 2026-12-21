# ao-asum — developer entry points. See ../ao/LAYOUT-conventions.md.
.PHONY: help build tests unit-tests integration-tests doc-tests \
mutation-tests cli-tests catalog gui-tests man check-man docs deploy undeploy verify \
deploy-docker deploy-podman deploy-k8s deploy-helm deploy-operator examples fmt clippy

help:              ## list the targets
	@grep -hE '^[a-z][a-z0-9-]*:.*##' $(MAKEFILE_LIST) \
	  | sed -e 's/:[^#]*##/	/' | sort | expand -t 20

build:        ## cargo build the workspace
	cargo build --workspace

tests:             ## the five TEST suites; catalog + mutants are opt-in
	bash scripts/aoex.sh asum test --skip mutation --skip catalog

unit-tests:        ## the #[cfg(test)] modules inside the crates
	bash scripts/aoex.sh asum test unit

integration-tests: ## tests/*.rs — each its own crate, public API only
	bash scripts/aoex.sh asum test integration

doc-tests:         ## the examples in the doc comments
	bash scripts/aoex.sh asum test doc

mutation-tests:    ## does a test actually ASSERT? (cargo-mutants; slow)
	bash scripts/aoex.sh asum test mutation

cli-tests:         ## the shell scenario suite (specs/test/cli/scenarios.tab)
	bash scripts/aoex.sh asum test cli

catalog:           ## what is testable here, and what tests it
	bash scripts/aoex.sh asum test catalog

gui-tests:         ## the GUI suite (gui/<app> workspaces)
	bash scripts/aoex.sh asum test gui

man:          ## regenerate committed man pages from the clap tree
	bash scripts/aoex.sh asum generate man

docs:         ## build the API docs into target/doc
	bash scripts/aoex.sh asum generate docs

check-man:    ## fail if committed man pages drift from the CLI
	bash scripts/aoex.sh asum generate man >/dev/null && git diff --quiet -- cli/man \
	  || { echo "man pages stale — commit the regenerated cli/man"; exit 1; }

deploy:            ## deploy by the host method, into $$AO_HOME (default /usr/local)
	bash scripts/aoex.sh asum install host

undeploy:          ## remove the host deployment
	bash scripts/aoex.sh asum uninstall host

verify:            ## check the host install: present, current, unmodified
	bash scripts/aoex.sh asum verify host

deploy-docker:     ## build the container image (specs/deploy/docker)
	bash scripts/aoex.sh asum install docker

deploy-podman:     ## build the container image with podman (specs/deploy/podman)
	bash scripts/aoex.sh asum install podman

deploy-k8s:        ## apply the manifests (specs/deploy/k8s)
	bash scripts/aoex.sh asum install k8s

deploy-helm:       ## install/upgrade the chart (specs/deploy/helm)
	bash scripts/aoex.sh asum install helm

deploy-operator:   ## install/upgrade the operator + CRDs (specs/deploy/operator)
	bash scripts/aoex.sh asum install operator

examples:          ## run the shipped examples as smoke tests
	bash scripts/aoex.sh asum example

fmt:
	cargo fmt --all

clippy:
	cargo clippy --workspace --all-targets
