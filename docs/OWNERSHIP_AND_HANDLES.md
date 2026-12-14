# Scheduler ownership: handles and tokens

Two P1 findings from the Chunky/WorldGuard probes, same class as the 5.0.0
`cancel_plugin` hole. This page recorded them as decisions; the status of each
is now stated at the heading.

## 1. The handle an async callback receives is unowned - **FIXED in 6.0**

Implemented in `bf3b20f`: `advance_async` invokes both async branches with a
local owner-bound clone (`self.handle.owned_by(&task.plugin)`), so submissions
are charged to the scheduling plugin. Regression tests reproduce the measurement
below: `async_callback_submissions_are_charged_to_the_scheduling_plugin`,
`async_callback_caps_are_separate_per_plugin`,
`foreign_plugin_cannot_cancel_async_callback_submissions`,
`repeating_async_callback_submissions_are_owned_too`.

Original measurement: 400 submissions from one async callback were accepted 128
/ rejected 272 at the shared cap, and `cancel_plugin("burst")` withdrew **0 of
128** queued tasks.

### Why it happens

`FoliaSchedulerHandle` carries `owner: Option<String>` (`src/folia.rs:148`).
`submit` stamps `PendingFoliaTask.owner` from that field, and the cap count is
per owner. `PluginContext::folia_handle()` returns
`server.folia_handle().owned_by(plugin_name)`, so a handle captured at enable is
correctly bound. But `AsyncOnceTask`/`AsyncRepeatingTask`
(`src/folia.rs:101-103`) are invoked with the scheduler's **base** handle, whose
owner is `None`; every submission from an async callback is therefore tagged
`<host>`, shares the 128 cap with every other plugin, and is invisible to
`cancel_plugin`.

### Shape

The scheduler, not the plugin, must bind at invocation:

```rust
// registration stores the owner alongside the task
struct PendingAsyncTask {
    owner: String,                    // from FoliaOwner at run_now/run_delayed
    // ... task
}

// invocation passes a handle bound to that owner
fn run(&self, task: &mut PendingAsyncTask) {
    let handle = self.base_handle.owned_by(&task.owner);
    (task.callback)(&handle);          // signatures stay &FoliaSchedulerHandle
}
```

* Signature stays `Box<dyn FnOnce(&FoliaSchedulerHandle)>`: the reference points
  at a local owner-bound clone, so the callback's `submit` calls are attributed
  to the plugin and counted against its own 128 slot budget.
* `cancel_plugin(plugin)` then withdraws those queued submissions by owner
  match, closing the measured hole. `cancel_owned`/`cancel_plugin` already
  compare `owner == Some(plugin)`.
* A host-scheduled async task (`FoliaOwner` minted internally for the host)
  keeps `<host>`; that is correct, not a fallback.
* `FoliaSchedulerHandle::owned_by` stays crate-private; only the scheduler mints
  the bound handle.

Until this lands, the supported workaround is to capture
`PluginContext::folia_handle()` at enable and use that handle inside the async
callback. It works today but is undocumented in README; document it next to the
scheduler capability either way.

Test to add with the fix: schedule one async task for plugin `A` and one for
`B`; each submits until the cap; assert `pending_len` is capped per plugin and
`cancel_plugin("A")` removes only A's queued tasks.

Files: `src/folia.rs` (AsyncScheduler implementation), the live host's async
runner. DE1/DE4 own them.

## 2. No scheduler owner outside a lifecycle hook

`FoliaOwner<'a>`/`SchedulerOwner<'a>` borrow `&'a str` from `PluginContext`
(`src/folia.rs:36-53`, `src/scheduler.rs`). A command handler receives
`&mut dyn ServerContext`, not a `PluginContext`, so `/chunky start` cannot mint
an owner and `/chunky cancel` cannot cancel the task it started. The probe's
workaround is a permanent daemon plus a shared stop flag (~40 lines versus
`getScheduler().runTask(plugin, ..)`).

### Shape A (recommended): owners own their name

```rust
pub struct FoliaOwner { plugin: Arc<str> }      // no lifetime
pub struct SchedulerOwner { plugin: Arc<str> }

impl PluginContext<'_> {
    pub fn folia_owner(&self) -> FoliaOwner;     // store at enable
    pub fn scheduler_owner(&self) -> SchedulerOwner;
}
```

* Minting stays `pub(crate)`; only `PluginContext` hands a token out, so
  unforgeability is unchanged.
* A plugin stores the token in its own state at enable; command handlers reuse
  it for `run_at_fixed_rate`/`schedule_*`/`cancel`. No host identity is guessed
  from `ServerContext`, and a plugin cannot name another plugin.
* Cost: `FoliaOwner<'_>`/`SchedulerOwner<'_>` lose their lifetime parameter and
  their `Copy` (an `Arc` is `Clone`, not `Copy`); call sites that pass a token
  twice add `.clone()`. This is a source break, so it belongs to the same major
  as the rest of the ownership work (6.0) or a later one, not a minor.
* `plugin_name()` returns `&str` from the `Arc<str>`; no other method changes.

### Shape B: pass a token to command handlers

`CommandDispatcher` knows the registering plugin's name, so it could pass a
minted `FoliaOwner`/`SchedulerOwner` to every `CommandHandler`. That fixes
commands without changing the token type, but it changes the handler signature
for every plugin and still leaves event handlers (also `ServerContext`-only)
unable to schedule. Shape A covers both with one type change.

### Refused: minting from `ServerContext`

A `ServerContext::scheduler_owner_for(plugin: &str)` would let any plugin name
any other plugin, which is the exact forgery 5.0.0 closed. `ServerContext` has
no plugin identity of its own, so it cannot mint a scoped token honestly.

Files: `src/folia.rs`, `src/scheduler.rs`, `src/manager.rs` (the two accessors).
DE1 owns the trait surface; DE8 owns the migration note (16 consumers).
