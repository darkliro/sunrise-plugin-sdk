# Mock defaults that can false-green a test

`MockServer::new()` installs `Box<dyn PermissionProvider>` as `AllowAll`
(`src/server.rs:507`). A permission gate therefore compiles, runs and **always
allows** against a fresh mock. The Chunky/WorldGuard probe's first veto test
("outsider must not break blocks") passed for the wrong reason until it installed
its own provider.

The default is not changed here: flipping it to `DenyAll` would break the
existing command/event tests that rely on permissive defaults, and it is not a
DE5 file. DE9 owns `server.rs` and adds the warning below.

## Test pattern for a veto

```rust
use sunrise_plugin_sdk::permission::{DenyAll, MapPermissionProvider, Tristate};

let mut server = MockServer::new();
server.set_permission_provider(Box::new(DenyAll)); // or a MapPermissionProvider
// now a denied path can actually fail
```

`MapPermissionProvider` is the usual choice when the test needs one allowed
actor and one denied actor:

```rust
let mut perms = MapPermissionProvider::new();
perms.set(insider, "protect.break", Tristate::True);
server.set_permission_provider(Box::new(perms));
```

## Proposed doc warning for DE9 (`MockServer::new`)

```rust
/// # Permission default
///
/// A fresh mock answers [`AllowAll`]: every permission gate compiles, runs and
/// passes. A test that asserts a veto must install its own provider with
/// [`MockServer::set_permission_provider`] (for example `Box::new(DenyAll)` or a
/// `MapPermissionProvider`) before the denied path can fail. Do not read a green
/// `MockServer` veto test as evidence that the permission check works.
```

No behaviour change is proposed for 6.0; the warning is the fix. A future
`MockServer::deny_all()` constructor is optional window dressing, not required.
