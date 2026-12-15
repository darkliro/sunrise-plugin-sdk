# Portable Build Guide (Building Sunrise Plugins Outside `pc-fixe`)

All 16 Sunrise ecosystem plugin crates and `sunrise-sdk-bridge` use sibling `path = "../sunrise-plugin-sdk"` dependencies during local multi-repo development. To build any plugin on a fresh machine without editing individual `Cargo.toml` files, override the SDK path via Cargo `[patch]` in `.cargo/config.toml` or a root workspace `Cargo.toml`:

## 1. Using a Git Tag Pin (`v8.0.0` / `v8.1.0`)

```toml
# .cargo/config.toml or workspace Cargo.toml
[patch."https://github.com/darkliro/sunrise-plugin-sdk.git"]
sunrise-plugin-sdk = { git = "https://github.com/darkliro/sunrise-plugin-sdk.git", tag = "v8.1.0" }
```

Or when cloning a single plugin repo alongside `sunrise-plugin-sdk`:

```bash
git clone --branch v8.1.0 https://github.com/darkliro/sunrise-plugin-sdk.git
git clone https://github.com/darkliro/sunrise-holograms.git
cd sunrise-holograms && cargo test --all-targets
```

## 2. Repository Inventory & Remotes

Run `./scripts/verify-portable-deps.sh` to audit all sibling repos, verify their `sunrise-plugin-sdk` version pins (`^8.0.0` / `8.1.0`), and list which repos have configured `origin` remotes vs local-only checkouts.
