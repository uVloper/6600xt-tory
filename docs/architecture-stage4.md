# Architecture integration checkpoint — descriptor and resource retirement

Base: 14eb5a7. This patch replaces stages 1–3; it includes their changes.
The existing attribution-v2 patch can remain. No Windows build or GPU run
has validated the integrated changes yet.

## Production-path experiments (opt-in)

- `VICTORY_BATCH_SNAPSHOT_RETIRE=1`: batched snapshot retirement (stage 1).
- `VICTORY_BATCH_DESCRIPTOR_RELEASE=1`: return adjacent dynamic descriptor
  ranges of the same heap with one registry and allocator lock per batch of
  at most 256 ranges. No heap reordering, eviction or descriptor writes.
- `VICTORY_COALESCE_RESOURCE_RETIRE=1`: one retained COM reference per
  identical resource pointer AND identical retirement submission number.
  Existing FIFO order, generic retirement, and bury lag are preserved.
  The index is cleared atomically with queue extraction, before COM drops
  outside the lock. If index reservation fails, retain the old path.
  This reduces queue bookkeeping, not necessarily GPU allocation bytes.

The existing State::tables_done comment identifies a pre-existing hazard:
resubmitted command lists may read dynamic slots already returned. We do
NOT null those slots or drop their resource refs here. Fixing resubmission
ownership is required before early descriptor/resource eviction is safe.
The journal is observational, not a dependency authority. No new waiting
rule is enabled, no draw intentionally discarded, and zero-copy remains
OFF. Stage 2 arena and file section probes must pass before integration.

## One compilation, selectable profiles

`cargo build --profile diag -p victory --features diagnostics --locked`

`play-architecture.ps1 -Exe $exe -Profile integrated` enables the three
production-path experiments plus the synthetic probes and write journal,
with physical segmentation and in-place OFF. It is a smoke/coverage run,
not a benchmark: probes and journal add work. Use the `performance` profile
(without probes/journal) and `baseline` for controlled comparisons using
this same executable. `descriptors` enables retirement and descriptor
changes only; `retirement` isolates snapshot retirement. Existing `probes`,
`journal`, `segment64` profiles remain. Only use segment64 after the
unsegmented test succeeds. All profiles disable broken-list skipping.

Report any compilation errors verbatim. Do not continue past a failed
`git apply --check`. Useful lines: `resource retirement queue`, `snapshot
retirement batches`, `shared arena probe`, `file backing`, `census,`,
`GPU write journal`, `without a host pipeline`, `DEVICE_REMOVED`.

The descriptor batch test checks overlapping ranges are counted once.
No claim of measured gains or finished new scheduler is made.
