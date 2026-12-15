# Portable Build Guide (Building Sunrise Plugins Outside `pc-fixe`)

All 16 Sunrise ecosystem plugin crates and `sunrise-sdk-bridge` declare the SDK as a sibling path dependency (`sunrise-plugin-sdk = { path = "../sunrise-plugin-sdk", version = "8.0.0" }`).

## 1. Sibling Checkout Layout (Recommended — Zero Manifest Edits)

Clone `sunrise-plugin-sdk` (`v8.0.0` tag or `main` for `8.1.0`) next to any plugin repo:

```bash
git clone --branch v8.0.0 https://github.com/darkliro/sunrise-plugin-sdk.git
git clone https://github.com/darkliro/sunrise-holograms.git
cd sunrise-holograms && cargo test --all-targets
```

## 2. Standalone Single-Repo Build (Replace `path` with `git`)

Cargo `[patch]` only overrides registry/git sources, not `path` dependencies. To build a single plugin without a sibling checkout, replace the `path` entry in that plugin's `Cargo.toml` with a git dependency:

```toml
sunrise-plugin-sdk = { git = "https://github.com/darkliro/sunrise-plugin-sdk.git", tag = "v8.0.0" }
```

## 3. Repository Inventory

Run `./scripts/verify-portable-deps.sh` to list all sibling repos, their current git SHA, `origin` remote status (`local-only` vs GitHub), and `sunrise-plugin-sdk` version pins.
