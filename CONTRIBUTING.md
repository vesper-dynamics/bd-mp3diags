# Contributing

Humans and AI agents follow the same workflow:

1. Read [AGENTS.md](AGENTS.md) and [docs/architecture.md](docs/architecture.md) to find the owning crate and module.
2. Keep changes focused and modules small. Add unit tests for every new binary edge case or UI state transition.
3. Run `./scripts/check` and confirm formatting, Clippy, tests, docs, and smoke checks all pass cleanly.
4. Keep commits clear and scoped to one logical change.
