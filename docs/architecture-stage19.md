# V2-19: small snapshot backing (experiment)

The CPU-and-snapshots run ending 2026-12-02 01:16 UTC reported 22,814
retired snapshots, 15,103 MiB cumulative returned bytes, 35 ms range
bookkeeping and 12,248 ms pool work. These totals are not frame timings.
The preceding menu idle period is excluded from gameplay comparisons.

`VICTORY_SMALL_SNAPSHOT_HEAP=1` uses fully initialized, fallible process
heap allocations for snapshots of at most 64 KiB, with 64 MiB of live
payload charged across active and idle allocations. It does not change
which ranges are declared, copied, compared or retired. Larger snapshots
and failed small allocations use the original sparse VirtualAlloc path.
The heap allocator may retain pages; the payload bound is not a bound on
its OS commit overhead. This is not a change to the emergency thresholds.

The new launcher profile is otherwise identical to V2-18 combined. The
baseline remains selectable. Compare identical gameplay checkpoints and
record pool_work_ms deltas, small_heap_created, small_heap_fallback,
small_heap_live_bytes, commit headroom, FPS and rendering correctness.

Two Rust tests cover the budget and backing ownership. Windows compilation,
unit tests and performance measurements remain required. No replay,
shared-memory coherence or descriptor invalidation redesign is included.
