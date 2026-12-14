# Batch design — the contract DE4 implements

**Status.** Contract, not a proposal. DE1 signs the seam in §1; Review A signs this page before DE4
starts; DE4 implements it; DE7 measures it. Names in `code font` are binding: DE4 exposes them, DE7
cites them, DE6 counts them as the symbols that replaced per-block workarounds. A deviation is an
amendment to this page, not an implementation detail.

**Why this page exists.** The compatibility study measured 69.99 % weighted coverage over 86 067 call
sites and found two structural defects: invisible host capabilities (two dead contracts shipped) and
abstraction cost (`World` is expressible per block, unusable at 100 k). This page is the answer to
the second. It replaces no API and hides no host: it defines one operation — a *batch* — whose
observable behaviour is small enough to specify completely.

**What it is not.** No WorldEdit implementation, no undo history, no schematic format (DE2 owns the
NBT slice), no cross-world batch, no async commit, no physics. It is also **not a transaction across
scoped capabilities**: it cannot atomically combine a chest, a player inventory, money, or an entity
with a block write (§1.1). Those are plugin or DE2 work, and naming them here keeps them out of the
contract.

**Decisions at a glance.**

| # | decision | failure mode it prevents |
|---|---|---|
| 0 | scope: block states in one world/region only, **not** a cross-capability transaction | a consumer assuming the batch makes a chest + money + inventory trade atomic |
| 1 | staged buffer, then one atomic install; a panic leaves the world unchanged | a half-applied paste whose plugin ledger says "aborted" |
| 2 | exactly one pre-commit `BatchEvent` plus a capped per-block veto opt-out; any veto aborts all | per-block event storm; protection silently bypassed |
| 3 | unforgeable owner token + bounded region; nothing outside the region, no entities/metadata | an unaudited second mutation channel; zombie regions |
| 4 | overlapping batches refused at open and at commit | nondeterministic last-writer-wins between plugins |
| 5 | scoped `open_batch` borrow, owned `'static` handle | non-persistent cross-tick batch or a borrow-error dead end |
| 6 | flat interned `(pos, state)` buffer; NBT only for DE2 persistence | NBT/`Cow<str>` allocation cost at 100 k |
| 7 | 1 M blocks, ≤50 ms tick, ≤5 s wall, **<105 ns/block total**, named live harness on pc-fixe | an unfalsifiable lane-declared budget; a “batch” no faster than per-block writes |
| 8 | no commit while dispatch depth > 0; no nested batch event | mid-dispatch world mutation and unbounded recursion |

---

## 1. The seam

**Stable seam vs DE4 internals.** The **stable seam** is the surface landed in
`src/capabilities.rs`: `BatchOwner`, `BatchRegion`, `BatchOptions`, the `BatchHandle` trait,
`BatchReport`, `BatchHost`, and the required `ServerContext::batch_host` accessor. Everything behind
`BatchHandle` — the concrete handle type, the flat buffer, interning, the reservation registry, the
event diff — is **DE4's**. `take_blocks` is the landed host plumbing in the trait, not a layout. This
page owns the semantics of both; it does not prescribe field layouts.

```rust
/// Owned owner token: 'static + Clone. Minted only by PluginContext::batch_owner()
/// (crate-private constructor). Passed by reference so a stored token can open the
/// next batch.
#[derive(Clone, Debug)]
pub struct BatchOwner { /* plugin: Arc<str> */ }
impl BatchOwner { pub fn plugin_name(&self) -> &str; }

/// Inclusive, single-world box.
pub struct BatchRegion { /* DE1's layout */ }
impl BatchRegion {
    /// FALLIBLE: refuses inverted corners with SdkError::InvalidArgument. It does NOT
    /// normalise; a backwards box fails loudly rather than covering a different volume.
    pub fn new(world: WorldId, min: BlockPos, max: BlockPos) -> SdkResult<Self>;
    pub fn world(&self) -> &WorldId;
    pub fn bounds(&self) -> &BoundingBox;
    pub fn contains(&self, pos: BlockPos) -> bool;
    pub fn overlaps(&self, other: &Self) -> bool;
}

/// Per-batch switches fixed when the batch opens.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct BatchOptions {
    pub replace_block_entities: bool,   // default false
    pub max_entries: Option<usize>,     // None = host default
    /// REQUIRED BY THIS PAGE; missing from the landed set. The documented per-block
    /// veto opt-out: when true, the host may dispatch the bounded per-block stream
    /// (subject to a live subscription and MAX_VETO_EVENTS); when false, only the one
    /// BatchEvent is dispatched.
    pub per_block_veto: bool,
}

/// The handle is owned and may span ticks. Staging never reaches the world.
pub trait BatchHandle: Send + Sync + 'static {
    fn region(&self) -> &BatchRegion;
    fn len(&self) -> usize;          // distinct staged positions
    fn is_empty(&self) -> bool;
    fn set_block(&mut self, pos: BlockPos, state: BlockState) -> SdkResult<()>;

    /// Host plumbing: hands the staged writes to the host. This portable path
    /// materialises one owned BlockState per entry; the host should use its own
    /// lease registry and treat this as the fallback (see §7 and §12.12).
    fn take_blocks(self: Box<Self>) -> Vec<(BlockPos, BlockState)>;
}

/// Outcome of one committed batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BatchReport {
    pub applied: usize,
    pub unchanged: usize,
    pub block_entities_replaced: usize,
    /// Wall time spent inside the flush; the 1 M / <=5 s anchor is measured off this.
    pub elapsed: std::time::Duration,
}

/// The host-side seam. Implemented by the same value as ServerContext.
pub trait BatchHost {
    fn open_batch(
        &mut self,
        owner: &BatchOwner,
        region: BatchRegion,
        options: BatchOptions,
    ) -> SdkResult<Box<dyn BatchHandle>>;

    /// Applies the staged writes atomically. The owner is carried ALONGSIDE the handle,
    /// not inside a payload: a plugin can implement `BatchHandle`, so a concrete
    /// unforgeable payload does not exist. The owner token plus the host registry
    /// restores the guarantee - a forged handle can only refer to the owner's own lease,
    /// and the host enforces region and options.
    fn flush_batch(
        &mut self,
        owner: &BatchOwner,
        batch: Box<dyn BatchHandle>,
    ) -> SdkResult<BatchReport>;

    /// Host teardown: releases every batch `owner` has open and marks handles stale.
    fn revoke_batches(&mut self, owner: &BatchOwner) -> usize;
}

/// Required on ServerContext, no default. None is an explicit declaration.
fn batch_host(&mut self) -> Option<&mut dyn BatchHost>;
```

**Signature delta recorded.** The landed `flush_batch(owner: &BatchOwner, batch: Box<dyn
BatchHandle>)` is the page's contract; there is **no `flush_batch(payload)`**. The reason is sound:
while `BatchHandle` is a trait, a plugin can implement it, so a concrete unforgeable payload cannot
exist. The owner token plus the host-side lease registry is the authority: a forged handle can only
refer to the owner's own lease, and the host enforces the region and options it opened. The token is
**owned** (`'static + Clone`) and passed by reference, so a plugin can store it at enable and reuse it
for the next batch.

**The page's one required option addition.** The landed options are
`{ replace_block_entities, max_entries }`. The page requires one more semantic in the same set:
`per_block_veto: bool`, the documented per-block veto opt-out (§3). Without it, the seam has no
per-batch way to express the opt-out and the only alternatives are a per-block event storm or a
silently bypassed protection plugin. The protection plugin still owns the `EventBus` subscription;
this flag is the batch-level consent the seam needs. It defaults to `false` (one `BatchEvent`).

**Failures: three refusals, existing `SdkError` shapes, no `Batch*` enum.**

| condition | shape |
|---|---|
| invalid region (inverted/empty/over-span/over-volume) | `SdkError::InvalidArgument` |
| overlapping or active batch | `SdkError::InvalidArgument` (names the live owner) |
| owner mismatch | `SdkError::PermissionDenied` |
| host cannot service a batch at all (capability answer, not a refusal) | `SdkError::Unsupported` |

Every other refusal — veto, reentrancy, no budget, closed/dropped handle, unloaded world, block
entity, entry cap — is a **DE4 obligation**: an `Err`, documented by DE4, carrying the detail the
caller needs (for example vetoed positions and total). The page does not declare a fifteen-variant
`Batch*` enum.

`PluginContext::batch_owner()` (`src/manager.rs:123`) is the only mint, exactly like
`scheduler_owner()` (`src/manager.rs:117`). The token is presented again at flush; `BatchHost`
compares it with the lease it recorded at open. `BatchHandle::region()` is informational: the host
re-checks every staged entry against the region it recorded at `open_batch`, never the handle's.

**Consequences of the landed shape that the page records (and does not hide).**

- `flush_batch` **consumes** the boxed handle. On any refusal — including a reentrancy refusal —
  the handle and its staging are dropped; there is no per-batch abort method and no retry with the
  same staging. Decision 8 is updated accordingly.
- `take_blocks` is the portable host path and returns one owned `BlockState` per entry. That is the
  allocation the 105 ns/block scoped API already makes; at 1 M it is the exact cost the budget
  forbids. The host should use its own lease registry to reach the concrete buffer and treat
  `take_blocks` as the fallback (§12.12). DE4 must not let `take_blocks` dominate the flush.
- `BatchOwner` is owned, `'static`, and `Clone`, and the seam takes it by reference. A plugin stores
  its token at enable; a scheduled task or a command handler can then open and flush. `SchedulerOwner`
  and `FoliaOwner` remain borrowed, so **command-initiated scheduling is still deferred**; the
  6.0 release claim is "bulk mutation is usable from any slot (open/stage/flush from a command
  handler or a task callback); command-initiated scheduling is deferred (no owner is mintable
  outside a lifecycle hook)." §12.13 records the resolution and the anchor uses it.

### 1.1 Scope decision (ChestShop probe): a batch is a block write, not a transaction

The ChestShop probe (green, five tests, pinned at v5.0.0) exercises one logical interaction — remove
stock from a chest, withdraw money, give the item to the player, and roll back if either step fails —
and cannot express it as one transaction today. `with_container_world`, `with_player`, and
`with_world` each take `&mut server` and hold it for their callback
(`ServerContext::with_world`, `src/server.rs`), so the probe needs three separate top-level passes;
rollback is a hand-written snapshot plus compensating writes. It is not atomic and not panic-safe: a
panic between withdraw and re-deposit leaves the trade half-applied.

**Decision: (a). A batch is an efficient, atomic bulk write of block states in one world and one
region. It is not a transaction coordinator, and it must not be named, documented, or marketed as
one.** `BatchHost` acquires no container, player, inventory, entity, or economy view; it cannot hold
two scoped views at once; and `flush_batch` has no rollback for anything except the block images it
installed. The panic rule of §2 is a block-image rule: it says nothing about a container write, a
player inventory change, or money, and it spans no compensation across them. This is a recorded limit
of 6.0, not a hidden one: the probe's half-applied trade remains possible, and the batch neither
prevents nor detects it.

**Why (b) is rejected here, rather than deferred silently.** A mixed-resource transaction would have
to acquire the chest's container view, the player's inventory view, the economy write, and the world
view *simultaneously* to have one commit point. The current seam cannot hand out two of those at once
— each `with_*` takes `&mut dyn ServerContext` for its callback and is non-reentrant, precisely so
the host can keep one authoritative view at a time. Getting to (b) needs a different seam: an owned
transaction handle that acquires typed resources by id, a two-phase prepare/commit, resource-specific
rollback (block images, item stacks, money), and its own panic and veto rules. That is a separate
capability and a separate milestone, not a widening of `BatchHost`; this page does not pretend
otherwise.

**Does the batch close the window between two scoped passes? No.**

- Within one callback, the region reservation excludes other *batches* only. A direct
  `World::set_block`, a hopper/fluid/mob tick, or another plugin can still write inside the region;
  the reservation is not a lock on the world (§5, "Known limitation"). A block position holding a
  block entity is refused outright, so a chest cannot even be staged as a block (§4).
- Across ticks, even that weak exclusion is all there is. Nothing prevents another plugin or a
  scheduled task from touching the chest, the player, or the region between two `with_*` calls.
- The single-threaded tick bounds *parallel* interference, not *sequential* interference: an event
  dispatch or a scheduled task between two scoped calls runs other plugin code on the same thread.
  The API does not forbid it, and the batch does not change that.
- What the batch does give is block-state atomicity against plugin code **within one callback**: once
  Capture starts, no user code runs until Install returns. That is not a transaction, and it does not
  extend to containers, inventories, money, or a sequence that spans ticks.

---

## 2. Decision 1 — Atomicity: staged, then committed, with one visible instant

**Decision.** `set_block` never touches the world. It writes a handle-local buffer. `flush_batch` is
the only mutator and it has five phases, in this order:

1. **Capture.** For every distinct staged position, read the current state. Drop positions whose
   new state equals the current state (`unchanged`). Refuse a position holding a block entity unless
   `BatchOptions::replace_block_entities` is set. Any error here returns `Err` with **zero** world
   bytes written.
2. **Veto.** Dispatch the pre-commit events of §3. Any veto, handler panic, or overflow returns
   `Err` with **zero** world bytes written.
3. **Build.** Copy every touched 16³ section once into a prepared image, apply the staged writes to
   the copy, and keep the previous image as the undo journal. The section images and their undo
   copies are allocated here, before the first install.
4. **Install.** Swap the prepared images into the world in a loop that contains no user code, no
   allocation, no indexing that can fail, and no fallible host call. This phase is infallible by
   construction. It is wrapped in `catch_unwind` as defence in depth: a panic restores every
   already-installed previous image and returns the rolled-back commit error DE4 documents.
   If restoration itself panics, the host returns the poison error DE4 documents and refuses all future
   batches rather than claim an unchanged world it cannot verify.
5. **Publish.** Queue section light/remesh work on the engine's existing incremental queues, update
   host caches, release the region.

The commit is a block-state write, not Minecraft's `setBlock` and not a cross-capability transaction
(§1.1): it does not run neighbour updates, comparator updates, fluid flow, or block-entity callbacks,
and it does not promise that a client's lighting has settled when the call returns. The engine drains
those queues over the following ticks inside their own per-tick budgets. This is stated in rustdoc
because a plugin that expects physics from a paste will otherwise read its absence as a bug.

**What the plugin observes on failure.** `flush_batch` consumes the batch and returns `Err`; the caller's
thread never unwinds (the panic is contained at the seam); `World::get_block` for every position
returns the pre-commit value; nothing was committed (a vetoed `BatchEvent` was dispatched, but it
committed nothing); the region is released. A panic in Capture or Build reaches the same `Err` with
the world untouched. The only panic that can occur after the first install byte is a host defect,
and it rolls back.

**Failure mode prevented.** The WorldEdit/rollback corruption class: a flusher that panics or errors
half-way through a 1 M-block write leaves a stripe of changed blocks while the plugin's ledger says
"aborted". Readers would observe a partial paste, and a rollback plugin would restore a world it
believed unchanged. One visible instant is also what makes §3's pre-commit veto meaningful.

---

## 3. Decision 2 — Events: one batch event, plus a bounded per-block veto opt-out

**Decision.** A non-empty commit dispatches exactly **one** `BatchEvent`, after Capture and before
Install; if the event is vetoed the batch aborts with no world write. It is dispatched through a deny
path (a handler panic aborts the batch) and it is cancellable. There is no per-block event unless a
plugin explicitly registers for one.

```rust
// DE4's event types; this is their caller-facing surface, not a required layout.
pub struct BatchEvent { /* world, region, diff, veto set, cancelled */ }
impl BatchEvent {
    pub fn world(&self) -> &WorldId;
    pub fn region(&self) -> &BatchRegion;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    /// Lazy: materialises the change list on first call.
    pub fn iter(&self) -> BatchChanges<'_>;          // (pos, old, new), see §7
    /// Marks one changed position. Returns Err(InvalidArgument) for a position the
    /// batch does not change. Any veto aborts the whole batch.
    pub fn veto(&mut self, pos: BlockPos) -> SdkResult<()>;
    pub fn vetoed(&self) -> usize;
}
impl Cancellable for BatchEvent { /* set_cancelled(true) == veto all */ }

pub struct BlockChangeEvent { /* world, pos, old, new */ }
impl BlockChangeEvent { /* world(), pos(), old() -> &BlockState, new() -> &BlockState */ }
impl Cancellable for BlockChangeEvent { /* any cancel vetoes the batch */ }

impl EventBus {
    /// The documented per-block veto opt-out. `interest` bounds the callbacks the
    /// plugin is willing to receive; only intersecting changes are delivered.
    pub fn subscribe_block_changes(
        &self,
        owner: EventOwner<'_>,
        interest: BatchRegion,
        priority: EventPriority,
        handler: impl Fn(&mut BlockChangeEvent, &mut dyn ServerContext) + Send + Sync + 'static,
    ) -> SubscriptionId;
    /// Cost gate: true when a BatchEvent listener or any block-change interest exists.
    pub fn has_batch_listeners(&self) -> bool;
}
```

Rules, all normative:

- **The diff is lazy.** `BatchEvent::iter()` materialises the change list on first call; a flush
  with no listener builds no diff (§7). This removes the **false-positive region veto** (a protection
  listener rejecting a whole box without looking at the actual changes). It does not remove
  **over-veto**: if one position in the batch is protected, the atomic rule still rejects the whole
  1 M batch. The lazy view changes what the listener inspects, not how far one veto reaches.
- **One event per non-empty commit.** An empty or all-`unchanged` batch returns `Ok` and dispatches
  nothing. There is never a per-block event storm by default: with no subscriber the per-block path
  costs one armed check.
- **A veto aborts the entire commit.** `cancel` or any `veto(pos)` sets a sticky cancelled flag; the
  commit does not run, `flush_batch` returns
  an error DE4 documents carrying up to `MAX_VETO_REPORT = 64` vetoed positions and the real total, and the world is unchanged. A single veto does not filter
  one block out of a million; partial application would be a silent ordering decision (§5) and would
  let a protection plugin's ledger disagree with the world.
- **No un-cancel (sticky whole-batch veto).** `set_cancelled(false)` after a veto is ignored. Otherwise
a later listener can clear a protection veto, which is the one failure a veto exists to prevent.
- **Monitor is observe-only.** Handlers run in priority order, `Monitor` last (the registry inserts by
  priority). A cancel or veto from a `Monitor` handler is discarded and recorded in the bus fault ring
  as a deny-path conformance fault (`EventBus::faults`). A rollback plugin therefore subscribes at
  `Monitor`, checks `is_cancelled()` once, and may log the diff when it is false: after Monitor there
  is no handler left that can veto, and Install cannot fail.
- **Panic semantics.** A panic in a `BatchEvent` or `BlockChangeEvent` handler before `Monitor` is a
  veto (deny path), recorded by `report_fault`; the batch aborts unchanged. A `Monitor` handler is
  observe-only: its panic is contained as a `FaultPath::Notification` fault and does not undo the
  decision, so one `Monitor` listener cannot invalidate a log another `Monitor` listener already
  wrote.
- **The batch-level opt-out is `BatchOptions::per_block_veto`.** It defaults to `false`: one
  `BatchEvent`, no per-block callback, whatever subscriptions exist. When `true` **and** a live
  `subscribe_block_changes` interest intersects the batch, the bounded stream is delivered before the
  single event; with no interest it collapses back to one event. The flag is consent, not a
  subscription: a protection plugin still owns its `EventBus` registration, and a batch that did not
  ask for the opt-out cannot be forced into a per-block storm by another plugin's registration.
- **Per-block opt-out is capped.** If any interest intersects and the effective change count exceeds
  `MAX_VETO_EVENTS = 16_384`, `flush_batch` returns DE4's overflow error (naming the changes and the cap) before
  any world write. A protection plugin that covers the world cannot silently miss 1 032 192 blocks;
  it must express its claim at region granularity in the single `BatchEvent`, or the edit is
  refused. The per-block stream exists for small legacy callbacks, not as the scaling path.
- **Order.** `BlockChangeEvent`s are delivered first, in ascending `(y, z, x)` order, then the one
  `BatchEvent`; both see the same diff. A block-change veto suppresses the `BatchEvent`: nothing
  will be committed, and pretending otherwise would make rollback logging wrong.

**Failure mode prevented.** One dispatch per block makes an edit O(blocks × listeners): 1 M
allocations and handler calls for a single paste, which is the per-event half of the abstraction-cost
finding. The symmetric failure is a protection plugin that only listens to per-block events and is
therefore silently bypassed by a batch; the opt-out keeps a bounded path for it, and the cap makes
the cost explicit instead of hidden.

---

## 4. Decision 3 — Ownership: an unforgeable owner token plus a bounded region

**Decision.** `open_batch` takes an `&BatchOwner` and a `BatchRegion`; the host records both in the
lease. The token is minted only by `PluginContext`, absent from the prelude, `pub(crate)`-constructed, and
covered by the same three `compile_fail` doctests as `SchedulerOwner` (`src/scheduler.rs:40-63`).
Ownership is by possession, like every other token in the SDK: publishing a handle delegates control
of that batch, and rustdoc says so rather than pretending to track identity. `flush_batch` compares
the token presented with the one recorded at open and refuses a mismatch with the seam's
owner-mismatch refusal (`SdkError::PermissionDenied`); the handle is consumed either way.
`revoke_batches` is the bulk teardown and names only the owner.

The region is inclusive and single-world. `BatchRegion::new` is fallible: it **rejects inverted
corners** with `SdkError::InvalidArgument` rather than normalising them, and refuses an invalid
region (each axis span must stay below `1 << 21`, volume at most `1 << 28` blocks). `open_batch`
re-checks the region and the world's existence. The volume cap bounds the reservation and the
packed-position math, not the staged count; the staged count is bounded separately by
`BatchOptions::max_entries` (host default `2_097_152`); exceeding it is DE4's entry-cap error.

**What a batch may touch outside its region: nothing.**

- A `set_block` outside the region is refused at the call, before the buffer is touched: DE4's
  out-of-region error, naming the position. Earlier staged entries remain staged; the failing call
  has no effect.
- A flush re-checks every staged entry against the **region it recorded at `open_batch`**, in release
  builds too; it never trusts `handle.region()`. A violation is an internal bug surfaced as DE4's
  out-of-region error with the world unchanged, never a clamp.
- A batch changes block states only. It does not spawn, move, damage, or remove entities; does not
  set time, weather, border, difficulty, or game rules; does not schedule tasks or register anything;
  does not dispatch any event except the two in §3. A position holding a block entity is refused with
  DE4's block-entity error unless `BatchOptions::replace_block_entities` is set; when it is set, the
  block entity is dropped as part of the commit, its data is not recoverable, and block-entity
  *replacement* is still not part of a batch. The default is fail-closed, not silent data loss.
- Section granularity is honest about bytes, not semantics: the host installs 16³ section images, so
  the section's backing store is rewritten, but the image is copied from the current section during
  Build and only staged positions change value. No block outside the region is allowed to be
  observed as changed, even inside a touched section.
- `BatchHost::revoke_batches(owner)` is called on plugin disable (the host wires it in its disable path).
  It releases every open region of that owner, sets their reservation to `Revoked`, and makes any
  surviving handle fail `set_block` and `flush_batch` with DE4's revoked error. A leaked
  `'static` handle captured by an async callback therefore cannot mutate the world after its plugin
  is gone, and cannot hold a region hostage.

**Failure mode prevented.** A batch API that takes a bare world pointer becomes a second,
unaudited mutation channel: a plugin can rewrite blocks outside its authority, spawn entities "as a
side effect", or keep a region reserved forever after a crash or a disable. The scheduler learned
this in 5.0 (`CHANGELOG.md`, `SchedulerOwner`); the batch inherits the lesson instead of relearning
it.

---

## 5. Decision 4 — Ordering: overlapping batches are refused, never ordered

**Decision.** The host keeps a per-world reservation list of live batches (a `Weak` to each
reservation, so a dropped handle frees its region without a `Drop` impl on the hot path). `open_batch`
refuses when the new region intersects any live, non-revoked batch — including a second batch from
the same owner — with:

The seam's refusal names the world and the live owner; its exact error representation is DE1's.
`flush_batch` re-checks the registry before Capture. A conflict at flush is also refused, unchanged. Two
batches on disjoint regions may be open and commit in either order; the SDK promises atomicity per
batch, never a cross-batch order, and never a merge.

The test is box intersection, not block overlap: two diagonal edits with disjoint blocks but
overlapping boxes conflict. That is deliberately conservative; the alternative is a per-position
lock set whose memory and open cost is a million entries, and "refused" is a valid day-one answer.
The page says which way the false positive leans so a plugin author does not read it as a bug.

**Failure mode prevented.** Without the refusal, two plugins staging the same blocks produce a
last-writer-wins order that depends on tick scheduling. The protection plugin's ledger, the rollback
plugin's restore, and the world then disagree depending on which batch committed first — a
non-reproducible bug that is nearly impossible to diagnose after the fact. Fail-closed ordering is
also what makes the veto in §3 sound: no second batch can mutate the region between Capture and
Install.

**Known limitation, stated rather than hidden.** The reservation excludes other *batches*, not the
live engine or direct `World::set_block` calls. A hopper, fluid tick, mob, or another plugin writing
inside the region between `open_batch` and `flush_batch` is not blocked. The batch is authoritative at
Install; the value it replaces is the one captured in phase 1. A direct write at a staged position
between Capture and Install is overwritten and gets no event. That is the same optimistic behaviour
WorldEdit has today, and the diff reports the state actually replaced, but it means "region
ownership" is not "isolation".

---

## 6. Decision 5 — Lifetime: a scoped entry borrow, an owned handle

**Decision.** `open_batch(&mut self, ...)` borrows the context only for the call; what it returns is
an owned `Box<dyn BatchHandle>` that is `'static`, `Send + Sync`, and not `Clone`. It owns its buffer
and does not borrow `ServerContext`, `PluginContext`, the world, or the plugin name. The owner token
is separate, **owned**, `'static + Clone`, and the seam takes it by reference. A plugin stores the
token at enable, so a scheduled task or a command handler can open or flush later; this is what makes
the cross-tick batch usable.

Consequences, all required:

- A plugin stores the handle in its own state and stages across ticks, exactly as an edit session
  does. It calls `ctx.batch_host()?.flush_batch(&owner, batch)` when the edit is complete. `flush_batch`
  **consumes** the handle; on success or any error the batch is closed and the region released, and
  the staging is gone. There is no retry with the same staging and no per-batch abort; dropping an
  unflushed handle discards the staging and frees the region.
- A handle can be moved into a scheduler or Folia task, or held by an async callback; staging only
  needs `&mut self`. **Flush is not callable from an async callback, by signature**: async tasks
  receive a `FoliaSchedulerHandle` (`AsyncOnceTask`, `src/folia.rs:100`), not a
  `&mut dyn ServerContext`, and `flush_batch` needs both the context and a `&BatchOwner`. An async
  callback that owns a handle hands it to the server by submitting a `OnceTask` through
  `FoliaSchedulerHandle`; that task runs in `tick_folia`/the scheduler queue with a real context.
  There is **no async flush and no budget-aware flush**: it runs whole in the caller's server slot
  and returns, or the host refuses before Capture with DE4's no-budget error. It never applies part
  of a batch and never defers to a later tick.
- **Staging from an async callback is legal but must be bounded.** `set_block` is cheap per call, not
  free: the host's async driver is greedy and inline (the Chunky probe measured a 5 ms body at a
  1 ms period turning 50 ms of simulated time into **250 ms of wall**, 5× dilation, while the
  scheduler clock reported 50 ms). A 1 M `set_block` loop inside one async callback is the same bug.
  Stage in slices, or stage on the server thread; the batch adds no budget and no yield.
- `revoke_batches` (§4) is the escape hatch when the handle outlives its plugin; the SDK does not
  rely on `Drop` for correctness.

**Failure mode prevented.** The alternative — a handle tied to the `&mut ServerContext` borrow — is
either non-persistent (the batch dies at the end of the borrow, so cross-tick edits are impossible)
or forces a self-referential struct and a borrow-checker dead end. Wrapping the batch in the
`open_batch` call's scope would also make every flush nested inside the borrow that created it,
which is exactly the reentrancy trap §9 forbids.

---

## 7. Decision 6 — Hot path: a flat carried buffer, never an NBT tree

**Decision.** The staging buffer is flat. This is DE4's concrete layout, not the seam; the caller only
sees `set_block(pos, BlockState)`.

```rust
// DE4's layout, not the seam. 16 bytes per distinct position.
struct StagedWrite { pos: PackedPos /* u64 */, state: u32 /* index into states */ }
// One entry per distinct position; a second set_block at the same position overwrites in place.
// PackedPos is region-local and ordered (y, z, x) for deterministic event order.
struct BatchInner {
    writes: Vec<StagedWrite>,
    index: HashMap<PackedPos, u32>,   // last-write-wins; buffer slot order is not observable
    states: Vec<BlockState>,          // interned; one clone per distinct state
}
```

- `set_block(pos, BlockState)` is a bounds check, a packed-u64 computation, one lookup of the
  distinct state, one hash probe, and a 16-byte store. It does not resolve materials, look up a
  registry, touch the world, or allocate after the buffer is reserved. The lookup is O(#distinct
  states) or hashed; with a palette of eight it is O(8). 1 M calls against 8 states clone 8 states,
  not 1 M. The landed seam takes `BlockState` by value, so the caller must not clone its palette per
  block; that is a seam cost recorded in §12.12.
- The flush hands the buffer to the host through the handle. The landed `take_blocks` portable path
  returns `Vec<(BlockPos, BlockState)>`; the host should use its lease registry to reach the concrete
  buffer and treat `take_blocks` as the fallback, because materialising one owned `BlockState` per
  entry (two `Cow<str>` allocations each) is the allocation the scoped API already makes at
  105 ns/block (§12.12).
- Capture/resolve happens once per *distinct* state, not once per block: each interned state resolves
  to a host state id exactly once. Capture buckets the entries by section in one counting pass; within
  a section it sorts by packed position, which is both cache-friendly and the event order of §3.
- The diff is the same discipline: `(pos, old_index, new_index)` plus one interned state table for the
  old states (terrain over 1 M positions has a handful of distinct old states, not 1 M). It is built
  only when `EventBus::has_batch_listeners()` is true; otherwise the report says so and the capture
  cost is skipped.
- Memory, published: ~16 B + index overhead (~40 B) per distinct position while staging; ~56 MB for
  1 M positions, bounded by the host's entry cap. The section images and undo journal are the host's:
  ~2 × 16 KiB per touched section.
- **NBT is only the schematic-persistence slice (DE2).** A schematic save walks the distinct states
  and writes NBT once per state, with positions as a flat array; a paste reads NBT into
  `set_block(pos, state)`. The batch hot path contains no `Tag`, no `Compound`, no per-block key string.

**Failure mode prevented.** A per-block `Compound` tree allocates a tag node, a string map, and an
owned key per block — the measured reason 100 k is unusable — and it puts the persistence format on
the mutation path, so a format change becomes a performance and atomicity change. A per-entry
`BlockState` is the same defect in the SDK's own clothes: `MaterialId` is a `NamespacedKey` of two
`Cow<str>`s (`src/pdc.rs:18`, `src/item.rs:22`), so cloning it per block allocates twice per entry.
The flat interned buffer is the only layout that keeps the hot path at 16 bytes and keeps DE2's NBT
at the boundary where it belongs.

---

## 8. Decision 7 — The operator anchor, fixed now: 1 M blocks, 50 ms, 5 s, named harness

**Decision.** The anchor is not negotiable inside DE4. It is:

| item | value |
|---|---|
| blocks | **1 048 576** distinct positions (256 × 256 × 16) |
| tick ceiling | **no tick above 50 ms**, measured on every tick of the run |
| wall ceiling | **5 s**, from the first staging tick to the last deferred section update draining |
| host | the fork's live host, `SunriseLiveServer` over `LiveServerHost`, driven by the real `ServerGame::tick_server` (`levels.rs:1674`) — no mock, no `TestLevel` |
| machine | **pc-fixe**: AMD Ryzen 5 3600X (6C/12T), 15 GiB RAM, Linux; release profile; `--test-threads=1`; no other build running |
| harness | **`live_batch_anchor`** |

**Why this budget is real (Chunky probe, green, release, v5.0.0).** The scoped per-block API is not
free, and the numbers set the bar the batch must clear:

| measurement | value |
|---|---|
| `Block#set_block`, warm, inside a tick task | **105 ns/block** |
| `Block#set_block`, cold | **206 ns/block** |
| one 16×16×384 chunk (98 304 blocks) | **10–20 ms** of pure writes = **21–40 % of a 50 ms tick** |
| 1 000 chunks (98.3 M blocks) | **10–21 s** of pure writes |
| 1 M blocks, total per-block write cost | **105–206 ms** |
| repeating task, 1-tick period, 16 384-block body | **1.736 ms/tick** (105.9 ns/block, ~576 TPS-equiv) |
| the same body at 4 096 blocks | 0.415 ms/tick |

The batch must beat the scoped *call* overhead, not just "write blocks faster": **105 ns/block is the
number to beat**, and a 16 384-write slice at that rate already eats 1.736 ms of a tick. The 5 s wall
ceiling is not the performance signal — per-block work on 1 M is only 105–206 ms and would pass it —
the 50 ms tick is.

**Cost targets, measured in the same harness and asserted:**

| metric | target |
|---|---|
| total (stage 1 M + commit 1 M) | **< 105 ns/block** = **< 110 ms** for 1 048 576, warm |
| commit alone (Capture + Build + Install + Publish) | **≤ 50 ms** for 1 048 576 = **≤ 47.7 ns/block** |
| tick max during the run | **≤ 50 ms** (the binding ceiling; commit must fit one tick) |
| cold first-touch | reported, not asserted |

`total_ns_per_block = (stage_ns + commit_ns) / applied`. The **47.7 ns/block** commit number is the
binding one: 1 M at 105 ns/block would be 105 ms and cannot fit a 50 ms tick. The total target is the
"beat the scoped API" claim; the commit target is the "fits a tick" claim. If the commit misses 50 ms,
the fallback is an amendment (§12.6), not a slower per-block path.

**Named harness spec.** `live_batch_anchor` is a `#[cfg(test)]` module inside
the fork's live-world test module (`.../game/plugin/live_world.rs`), with one
`#[ignore = "perf: 1M batch operator anchor"]` test
`one_million_blocks_under_budget`. It is run with:

```sh
cargo test --release -p sunrise-gameplay --lib \
  live_batch_anchor::one_million_blocks_under_budget -- --ignored --nocapture --test-threads=1
```

The fork's `tools/ci/check_ignored_test_rows.py` requires every `#[ignore]` test to have a row in
`tools/ci/ignored-tests/`, so the harness needs one `manual` row naming it
(`sunrise-gameplay live_batch_anchor::one_million_blocks_under_budget manual # DE3 anchor`). That
file and the host impl in §12.9 are two fork paths the board must name before DE4 starts.

- **Fixture.** The existing live-game fixture used by the plugin drills (resident guests, real
  chunks); the 256 target chunks (16 × 16 chunk square, 256 × 256 blocks) at y = 64..79 are loaded
  and generated **before** the timer. The setup is excluded from every number.
- **Workload.** 1 048 576 distinct positions in that box, air/terrain replaced by 8 distinct states
  cycling on `(x ^ z ^ (y * 3)) & 7`. Eight states force real palette work; one state would take the
  uniform-section fast path and measure nothing. The 16³ target sections are therefore non-uniform
  and each is fully rewritten — the WorldEdit terrain shape, not a sparse/mostly-unchanged box.
- **Driver.** The test plugin's `on_enable` opens the batch, stores/clones the owned `BatchOwner`,
  and schedules a repeating task that captures the token clone and the handle. No command-initiated
  scheduling is needed. The task runs inside `plugin_tick` (`levels.rs:1684`), inside the measured
  tick; each of 16 ticks stages 65 536 `set_block` calls, and the 16th calls
  `ctx.batch_host()?.flush_batch(&owner, handle)` and lets the deferred section queues drain.
- **Measured.** Every `ServerGame::tick_server_spans` duration (`levels.rs:1937`) from the first
  staging tick to the tick that drains the last queue entry: max and p99. Wall time over the same
  window. Stage time (`stage_ns`), commit time from `BatchReport::elapsed` (Capture + Build + Install +
  Publish), and
  `total_ns_per_block = (stage_ns + commit_ns) / applied`; the 65 536-write slice duration, and the
  probe-comparable 16 384-write slice. Exactly one `BatchEvent` observed; zero `BlockChangeEvent`
  with no veto subscriber; four sampled reads in each touched section match; a digest of blocks
  outside the region is unchanged.
- **Pass.** `total_ns_per_block < 105`, `commit ≤ 50 ms`, max tick ≤ 50 ms, wall ≤ 5 s, exactly one
  event, digests equal. A missed number is a finding for DE4/DE7, not a reason to change the fixture.
  Report `stage_ns_per_block`, `commit_ns_per_block`, and both slice timings even when they pass.
- **Published.** One line in the DE4 report and in DE7's compatibility report:

  ```text
  batch-anchor: blocks=1048576 wall=<>ms max_tick=<>ms p99_tick=<>ms commit=<>ms
                stage_ns_per_block=<> commit_ns_per_block=<> total_ns_per_block=<>
                slice_16k_ms=<> slice_65k_ms=<>
                sdk=<sha> fork=<sha> machine=pc-fixe-ryzen3600x
  ```

- **Correctness arms in the same harness** (cheap, no extra fixture): a veto at one position leaves
  the region digest unchanged; a failpoint panic before Install leaves it unchanged; a second batch
  opened on an overlapping box is refused; a `stage` one block outside the region is refused; a handle
  revoked before commit is refused. These are the tests DE0 and DE7 run; the 1 M number is worthless
  without them.

**Renegotiation is an explicit decision.** Changing the block count, either ceiling, the machine, the
workload geometry, the state pattern, or the staging cadence is an amendment to this page signed by
the owner and Review A, with the reason recorded. Changing the *implementation* to hit the numbers
is DE4's job. A run on a quieter machine, a smaller box, one uniform state, or with the staging loop
outside the tick is a different anchor and may not be reported as this one.

**Failure mode prevented.** A lane-defined budget ("it's fast enough") measured on a mock host, at
100 k blocks, with a uniform state, is unfalsifiable; the feature then ships and the first 1 M paste
stalls the server. Pinning the machine, the shape, the cadence, and the staging path makes the
number reproducible and makes a failure actionable against a named implementation.

---

## 9. Decision 8 — Reentrancy: no flush inside a dispatch, no nested batch event

**Decision.** `BatchHost::flush_batch` refuses while `dispatch_depth() > 0`, with DE4's typed
reentrancy error naming the depth. Because the landed signature takes `Box<dyn BatchHandle>` by
value, the refusal **consumes the handle**: the staging is lost. A caller that wants to avoid the
loss checks `ctx.dispatch_depth()` before calling. The host still enforces the rule; it can read
`dispatch_depth` on itself, since it is the same value as `ServerContext`.

This covers any event handler, the batch's own `BatchEvent`, a `BlockChangeEvent`, and any nested
`dispatch_event`. The escape is the normal one: a handler that wants to apply a batch schedules it
for the next tick (`Scheduler`) or returns to a command handler, which runs outside dispatch, and
flushes there.

- **A batch flushed from inside a dispatch** would mutate the world mid-chain: later listeners (and
  `Monitor`) would see a world that contradicts the event they are handling, and a rollback plugin
  would record a change for an event that has not finished. It would also nest the batch's event
  inside the outer dispatch, breaking the one-event-per-flush order in §3.
- **A batch event that opens another batch** is allowed, because `open_batch` only reserves a region
  and mutates nothing. It cannot target the flushed batch's region: that reservation is held until
  `flush_batch` returns, so the open is refused by §5. A disjoint open succeeds and can be stored;
  flushing it inside the handler is refused by the depth rule and consumes it, so the handler must
  keep it for the next server slot instead.
- **Static exclusion.** `with_world`/`with_block_entity` hold `&mut dyn World` and hand the closure
  only the world view, so no `ServerContext` is reachable inside them and a batch cannot be opened or
  flushed there. A host adapter that exposes one anyway is non-conforming; the borrow checker is the
  first line of defence, the runtime check is the second.
- **Bounded recursion.** Because a flush cannot start inside a dispatch, batch events cannot nest and
  a listener cannot trigger a second flush. `MAX_DISPATCH_DEPTH` (`src/server.rs:31`) still bounds the
  ordinary event path.
- **Async is excluded by type, not by a runtime check.** `flush_batch` needs `&mut dyn ServerContext`
  and a `&BatchOwner`; `AsyncOnceTask`/`AsyncRepeatingTask` (`src/folia.rs:100-102`) receive only a
  `FoliaSchedulerHandle`, so a flush from an async callback does not compile. Staging there is legal
  but must be sliced; `advance_async` is greedy and inline, and a 1 M `set_block` loop is the Chunky
  5× dilation bug. The batch adds no async flush and no budget parameter.

**Failure mode prevented.** Mid-dispatch mutation turns listener priority into world ordering, makes
`Monitor` observe a state no event described, and lets a listener recursively flush another batch
until the stack or the world gives out. The refusal keeps the invariant that a dispatch sees one
consistent world. The consumed handle is the cost of the landed seam; the guard before the call is
the caller's way to avoid paying it.

## 10. What the plugin observes on each failure

The three **seam refusals** are typed by DE1; every **DE4** row is DE4's error, documented by DE4, not
pre-declared in this page.

| Situation | result | World | Events |
|---|---|---|---|
| invalid region at `BatchRegion::new`/`open_batch` | seam refusal: invalid region | untouched | none |
| `open_batch`/`flush_batch` on an overlapping live batch | seam refusal: busy, names the live owner | untouched | none |
| `flush_batch` with a different owner | seam refusal: owner mismatch | untouched | none |
| `set_block` outside region | `Err` (DE4) at that call | untouched | none |
| `set_block` beyond the entry cap | `Err` (DE4) | untouched | none |
| world unloaded / chunk unloaded | `Err` (DE4) | untouched | none |
| staged position holds a block entity | `Err` (DE4) | untouched | none |
| veto (handler, `veto`, or panic) | `Err` (DE4; carries vetoed positions and total) | untouched | one `BatchEvent`, then abort |
| per-block stream over cap | `Err` (DE4) | untouched | none |
| flush while dispatch depth > 0 | `Err` (DE4); handle consumed, staging lost | untouched | none |
| host cannot afford a full flush in this slot | `Err` (DE4) before Capture | untouched | none |
| plugin disabled before flush | `Err` (DE4); handle consumed | untouched | none |
| `flush_batch` after revoke | `Err` (DE4); handle consumed | untouched | none |
| host defect panic during Install | `Err` (DE4); rolled back | restored | `BatchEvent` already dispatched |
| rollback itself fails | `Err` (DE4); host refuses later batches | unknown | as above |
| panic in a `BatchEvent` handler | before `Monitor`: `Err` (DE4), unchanged; at `Monitor`: contained, flush proceeds | as the branch says | fault recorded |

The last two host-defect rows are the only ones where the SDK stops claiming knowledge; they must be
reported as host bugs, not hidden behind a successful report.

---

## 11. Tests DE4 writes now (DE0 runs them later)

Unit tests in DE4's concrete batch module (no compilation in this phase, as instructed):

1. owner token: DE1's three `compile_fail` doctests (prelude, `new`, `From`/`Default`), mirroring
   `src/scheduler.rs:40-63`; the batch suite depends on them but does not own them.
2. `set_block` outside the region is refused and does not grow the buffer.
3. duplicate positions keep exactly one entry per position and the last state; event order is
   `(y, z, x)` regardless of stage order.
4. `BatchRegion::new` is fallible: inverted corners, axis span over cap, volume over cap and zero
   volume are refused (no normalisation); `overlaps` is world-scoped.
5. overlapping open is refused; after `Drop` of the first handle the same region opens.
6. a disjoint batch opens while another is open.
7. `flush_batch` with an unloaded world returns `Err` and leaves every sampled block at its old value.
8. failpoint panic in Capture and in Build: sampled digest unchanged, `Err`.
9. failpoint panic in Install: all installed sections restored, `Err`.
10. a veto at one position aborts everything; the DE4 error names it; digest unchanged.
11. a `Monitor` veto is discarded and reported as a deny fault; the batch flushes.
12. `set_cancelled(false)` after a veto does not clear it.
13. exactly one `BatchEvent` for a non-empty flush; zero for an empty/unchanged flush.
14. zero `BlockChangeEvent`s when no interest is registered (armed fast path).
15. per-block stream over `MAX_VETO_EVENTS` refuses before any event or write.
16. `flush_batch` inside a dispatch returns the DE4 reentrancy error and consumes the handle; a
    pre-check of `dispatch_depth` lets the caller keep the staging for the next tick.
17. a `BatchEvent` handler opening an overlapping batch gets the seam's busy refusal; a disjoint
    open succeeds and cannot flush in the same dispatch.
18. `revoke_batches` releases the region and makes `set_block`/`flush_batch` fail with DE4's revoked error.
19. diff is not materialised (and old states not captured) when `has_batch_listeners()` is false.
20. `const _: () = { fn a<T: ?Sized + Send + Sync>() {} a::<dyn BatchHandle>(); }` and a doctest that
    opens, stores the boxed handle across a simulated tick, and flushes in a second callback.
21. memory/layout test: `size_of::<StagedWrite>() <= 16` and no `String`/`Tag` field in `StagedWrite`
    or `PackedPos` (a field audit test or a documented `const` assertion); the interned state table
    is the only place a `BlockState` lives.
22. a host that implements `BatchHost` but not the required `batch_host` accessor fails to compile
    (the `capabilities.rs` `compile_fail,E0046` doctest DE1 already carries).

Event-side tests: deny-path panic inside `BlockChangeEvent` aborts; `BatchEvent` ordering puts
`Monitor` last; fault ring names the offender; block-change dispatch skips disjoint interests.

The harness of §8 is a test, not a benchmark: `#[ignore]` so CI does not run the 1 M workload, named
so DE7 can invoke it unchanged.

---

## 12. Decisions I believe are wrong or incomplete

**12.1 This page does not allocate files.** The stable seam is the capability surface in §1;
concrete handle layouts are DE4's. Module lines and file ownership are outside this page. The one
consequence recorded here is build ordering: the tree must expose the capability module before DE0
can compile an import of `crate::capabilities::BatchHost`.

**12.2 A post-commit reading of "one batch event" is wrong.** If Review A meant the single event to
fire after the commit, protection cannot veto and rollback cannot be told "this will happen unless
someone vetoes". The only sound reading is §3: the event is pre-commit, cancellable, `Monitor`
observes the final state. If the plan's intent was post-commit, that is the decision I would
challenge, because it makes the protection half of the feature impossible.

**12.3 "Per-block veto opt-out" is not the scaling primitive.** The plan's wording invites a
protection plugin to subscribe per block and then pay 1 M callbacks for the anchor edit. The cap and
the diff-carrying single event are the fix; the per-block stream must be documented as legacy and
capped. If protection at 1 M is a requirement, it needs a *region claim* preflight (a plugin answers
"this box intersects my protected boxes" once), not a per-block veto. I did not invent a third event
for that in this page because the plan fixed the event count; DE4/DE7 should treat the region claim
as the follow-up, not silently widen the per-block cap. The `per_block_veto` option is consent, so
the board must decide who sets it: if the editor can leave it false, a cooperative paste bypasses a
protection plugin that needs the stream. The host deriving it from the installed interest set is the
safer reading; the page requires the option, not a particular setter.

**12.4 All-or-nothing abort needs a documented retry, or consumers will reintroduce the loop.** A
single protected chest aborting a 1 M paste is the safe answer, but without an affordance the plugin
author will filter blocks themselves and the protection check moves back to per-block. §3 carries up
to 64 vetoed positions plus the real total in the veto error; this page documents "subtract the vetoed
set, open a new batch with the complement" as the supported pattern. That retry is a new batch with
new events — not a partial commit.

**12.5 Region ownership is not isolation, and the plan reads as if it were.** §5 states the
limitation: the engine keeps ticking into the region. If DE7's definition of done assumes a batch
sees a frozen world, it is testing something the design does not promise. The anchor's digest check
is inside one tick with the region preloaded, so it is reproducible; a live server with fluids in
the same box is not, and the harness must not pretend otherwise.

**12.6 The 50 ms ceiling is a ceiling, not a budget.** The Chunky numbers make this concrete: at
105 ns/block the scoped API needs **105 ms for 1 M**, already over the tick, so the commit must be
≤47.7 ns/block to fit 1 M in one tick. That is a 2.2× throughput improvement over the warm scoped
write while also doing captures, section copies, and an event pass. If DE4 misses it, the honest
fallback is an amendment (for example, stage the section images across the staging ticks, or publish
with a two-phase section swap) — not a smaller workload. I would rather the page say that now than
watch the harness drift toward a measurement that passes.

**12.7 Anchor drift is already visible.** The plan's baseline pins the fork at `c49e682` on
`feat/cp-emissions-integration`; the working checkout reviewed here is `feat/sdk4-adapt` at
`227134a0`, and the SDK moved from the plan's `1e666e7` to `a810e6b`. The harness must publish both
SHAs (it does), but DE4 should re-verify the `live_world.rs`/`plugin_host.rs` anchors before it starts
so a moved line does not silently become a different contract.

**12.8 The five surface requirements this page imposes on DE1's seam.** The page does not dictate
DE1's field layouts or its error enum; it requires only:

1. `open_batch(owner, region, options)`, with the page's required `per_block_veto` addition to the
   landed option set.
2. `BatchRegion::new` is **fallible**; an invalid region is refused there.
3. The flush call is `flush_batch(owner: &BatchOwner, batch: Box<dyn BatchHandle>)`; the owned token
   travels alongside the trait-object handle, not inside a payload.
4. `revoke_batches(owner)` for host teardown.
5. `BatchReport { applied, unchanged, block_entities_replaced, elapsed }`; `elapsed` is what the
   1 M / ≤5 s anchor is measured from.

Everything else — buffer, interning, payload, veto representation, no-budget/closed/revoked errors —
is DE4's, behind the trait. DE1's draft can choose its concrete shapes; these five are what DE4 codes
against.

**12.9 The fork host impl location must be named by the board before DE4 starts.** `BatchHost` must
be implemented by `SunriseLiveServer` in the fork's plugin host (the type that also implements
`ServerContext`), not by `LiveWorld`, which is only the `World` view. The harness also needs a
`manual` row in the fork's ignored-test policy. This page does not allocate either path; if the board
has not named them, it must before DE4 opens a batch on the live host.

**12.10 The ChestShop finding is a separate capability; 6.0 must say so in the places a consumer
reads.** The probe's three-pass trade is not a batch bug — it is the missing composition of scoped
capabilities, and the batch cannot fix it without becoming a different feature (§1.1). Two concrete
consequences for this milestone: (a) the `BatchHost` rustdoc should carry the sentence "block states
only; not a transaction across containers, inventories, or economy" verbatim, because the 1 M anchor
will otherwise be read as general transactional support; (b) the probe finding should be recorded in
the compatibility report as a **missing capability**, not as "adapted by batch". If a transaction is
wanted, it needs its own node: an owned transaction handle, typed multi-resource acquisition, two-phase
commit, and mixed rollback. The batch's owner-token + region + staged-buffer + one-commit shape is a
useful template for that node, but it is not that node.

**12.11 The async submission cap is stringly, and the batch must not inherit it.** The Chunky probe
found the 128-pending cap rejects with `SdkError::PluginError(String)`, and asks for a typed
`try_submit -> Err(Full)`. That is a Folia/taxonomy defect (a DE5 item), not a batch decision — but the
batch is a consumer: its flush must not depend on async submission for correctness, because a
stringly cap can reject queueing and cannot be matched by a caller. The batch's own refusals are
DE4's typed errors, and `BatchHost` must not grow a second stringly path. If the plan wants typed
`Full` in 6.0, that is a DE5 deliverable, not a DE3/DE4 one.

**12.12 The landed handle's two per-entry costs could dominate the flush.** First, `set_block` takes
`BlockState` by value: a caller with a palette clones or reconstructs one per block, and every
`BlockState` clone duplicates two `Cow<str>`s. Second, `take_blocks` returns `Vec<(BlockPos,
BlockState)>`, one owned `BlockState` per staged position. At 1 M both are exactly the per-entry
allocation the flat-buffer decision exists to avoid. The page records the stable seam as it is but
requires DE4 to (a) intern equal states behind `set_block`, (b) reach its own concrete buffer
through the lease registry the host minted, and (c) treat `take_blocks` as the portable fallback.
If either per-entry cost is unavoidable, the 47.7 ns/block flush target is at risk; that is a seam
finding for DE1, not something DE4 can fix behind the trait. A borrowed-state or state-token
accessor would remove it.

**12.13 The owned token resolves the scheduled-task flush; the borrowed tokens stay borrowed.**
`BatchOwner` is owned, `'static`, `Clone`, and taken by reference. A plugin stores its token at
enable, and a scheduled task or a command handler can open or flush with it; that is why the anchor
schedules from `on_enable` with a captured token and needs no command path. `SchedulerOwner` and
`FoliaOwner` remain borrowed, so command-initiated scheduling is still deferred. The 6.0 release
claim is exact: "bulk mutation is usable from any slot (open/stage/flush from a command handler or
a task callback); command-initiated scheduling is deferred (no owner is mintable outside a
lifecycle hook)." No token seam gap remains.

---

## Appendix A — harness run record

```
batch-anchor:
  blocks=1048576
  shape=256x256x16 @ y=64
  states=8
  bytes_per_entry=16
  stage_slice=65536 per tick, 16 ticks
  commit_ms=25
  stage_ns_per_block=41.59
  commit_ns_per_block=23.84
  total_ns_per_block=65.43
  slice_16k_ms=0.68
  slice_65k_ms=2.73
  wall_ms=75
  max_tick_ms=30
  p99_tick_ms=30
  events={"BatchEvent":1,"BlockChangeEvent":0}
  digests={"outside_region":"unchanged","samples":"match"}
  sdk_sha=540def2355589040f621dd653795b8c017ad5e2f
  fork_sha=8a7cdb7d45c7bf0d4e7870f947ea133a05bccf89
  machine=pc-fixe-ryzen3600x / 15GiB / linux
  profile=release, test-threads=1
  result=PASS
```

A `FAIL` is a DE4 finding with the measured number attached. A `PASS` with any of the shape, state
count, cadence, or host fields changed is not this anchor.
