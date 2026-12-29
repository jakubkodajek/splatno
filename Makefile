# Convenience wrapper for humans, agents and CI on Linux and macOS (and Git
# Bash on Windows). The cargo and npm commands in AGENTS.md are the source of
# truth; CI runs them directly on three operating systems.
.PHONY: setup fmt fmt-check lint test test-core frontend deny msrv agents hooks release-test check dev

DESKTOP := apps/splatno-desktop
LOCKED := --locked

setup: ## Install frontend dependencies and build the frontend the desktop crate embeds
	cd $(DESKTOP) && npm ci && npm run build

fmt: ## Format all Rust code
	cargo fmt --all

fmt-check: ## Check formatting (CI)
	cargo fmt --all --check

lint: fmt-check ## rustfmt check + clippy with warnings as errors
	cargo clippy --workspace --all-targets --all-features $(LOCKED) -- -D warnings

test: ## Whole workspace (needs WebKitGTK on Linux and a built frontend)
	cargo test --workspace --all-features $(LOCKED)

test-core: ## Core, keychain, MCP server and CLI only; no Tauri system libraries needed
	cargo test -p splatno-core -p splatno-keychain -p splatno-mcp -p splatno-cli --all-features $(LOCKED)

frontend: ## svelte-check, WCAG contrast check, update state check, production build
	cd $(DESKTOP) && npm run check && npm run check:contrast && npm run check:updates && npm run build

deny: ## Dependency audit (needs cargo-deny)
	cargo deny check advisories bans licenses sources

msrv: ## Minimum supported Rust version
	cargo +1.92 check --workspace --all-targets $(LOCKED)

agents: ## Generated agent files are in sync with .claude/
	python3 scripts/sync_agents.py --check

hooks: ## Claude Code hooks block what they should
	bash scripts/test_hooks.sh

release-test: ## The release workflow refuses what it should (Linux only; needs minisign, jq, PyYAML)
	@if [ "$$(uname -s)" = Linux ]; then \
		python3 scripts/test_release.py; \
	else \
		echo "release-test skipped: it needs Linux (GNU tools and bash 4). CI runs it."; \
	fi

check: agents hooks release-test frontend lint test ## Everything CI runs on Linux except deny and msrv

dev: ## Desktop app in dev mode on the real database (see apps/splatno-desktop/README.md for demo data)
	cd $(DESKTOP) && npm run tauri dev
