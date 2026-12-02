# V2-07/08/09 consolidated candidate

Base: user-supplied VIctory-source-current.zip (HEAD a5b5b2c plus local edits).
Apply once to that exact local tree; do not apply stages 07 or 08 separately.

- Stage 07: DirectStorage temporary-buffer admission, recoverable allocation,
  renderer reclaim notification and prelude reuse under pressure. This does
  not make all engine/driver allocations recoverable or guarantee stability.
- Stage 08: opt-in grouped dirty descriptor reads, with per-range fallback.
- Stage 09: opt-in secondary texture-service indexes by write number and
  retry/fresh class. Each indexed entry carries its due frame. Avoids sorting
  the backlog or materializing all due entries on each service call. Exact
  existing retry-first and alternating newest/oldest order; stale completion
  reports still rejected. Indexes add per-slot memory and O(log N) mutation
  overhead. Delayed entries may still require scanning; census remains O(N).
  No texture work intentionally skipped. Full-sort path remains available.
- The structural launcher offers a new test profile enabling stages 08/09
  over the existing flat-window/prelude-pool configuration; all V2 physical
  sharing, coherency and retirement experiments remain off for this profile.
  Stage 07 is included in both profiles, so comparisons isolate 08/09 together.

## Validation

Build: cargo build --profile diag -p victory --features diagnostics --locked
Test: cargo test -p victory-gpu --features diagnostics texture_service_index_preserves_order_and_mutations --locked

Use scripts/VIctory-Launcher-structural.ps1. Keep identical game scene,
resolution, cache conditions and debug settings. Compare its new profile
against Flat windows + prelude pool. Check texture backlog, descriptor read
counts, draw omissions, GPU busy estimate, commit peak and frame time. If
needed isolate the indexes with VICTORY_BATCH_DESCRIPTOR_READS=0 or
VICTORY_TEXTURE_SERVICE_INDEX=0. Do not infer a gain from a black screen.

## Open architectural blockers

The current detached command-list path can lose later resubmissions; the
synchronous path can return dynamic descriptor slots before a resubmission.
A complete fix requires recording-generation ownership across queue flights,
including split lists, upload resources, descriptor spans and native list
allocator lifetimes. The present candidate does not implement that rewrite.
Physical write coverage is observational, not an authority for removing
CPU/GPU synchronization. Shared physical backing still needs GPU validation.
No 30 FPS claim is justified until rendered gameplay, frame timings and
memory stability are measured on Windows/RDNA2. No Rust/Windows compilation
or runtime test was performed in the patch-authoring environment.
