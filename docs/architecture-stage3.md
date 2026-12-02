# Architecture stage 3 — write-declaration journal

Based on 14eb5a7; this integrated patch includes stages 1 and 2. Do not
apply them again. The existing CPU mapping attribution patch can remain.

The diagnostic journal captures buffer write declarations, including
picked bindless UAVs, at submission preparation. It resolves intersections
with registered section views to physical byte intervals and assigns a
new identity on each section registration. It merges overlapping ranges,
records bounded in-flight submissions and reports physical overlap against
previous submissions not yet reported FINISHED. It is NOT authoritative
for fences, remap correctness, dirty pages, or resource lifetime. The
observed ranges describe potential writes, not actual GPU stores. Copies
may refer to earlier mappings, private/unmapped addresses are unresolved,
and texture writes and other write paths are not fully represented. No
rendering, waiting, or invalidation decision consumes the journal yet.

The journal retains at most 32 flights and 65536 interval capacity; a
single batch stops collecting at 32768 intervals. Capacity loss keeps
coverage unknown until the lost submission is reported finished. A new
section using an old handle does not reuse its identity. The lock on the
view registry is released before taking the journal lock. The observer is
opt-in (VICTORY_GPU_WRITE_JOURNAL=1), diagnostics builds only. It may add
CPU overhead, so keep it off for performance comparisons.

Tests cover merged aliases, distinct section identities, touching vs.
overlapping intervals, retirement and incomplete/overflow coverage.
Actual GPU-store visibility and generation-safe invalidation are still
pending integration. No eviction policy is changed.

## First validation (one build, controlled profiles)

Use scripts/play-architecture.ps1 after compiling the diag build:
- baseline: current production behavior with broken-list skipping disabled.
- retirement: same baseline with batched snapshot retirement.
- probes: retirement plus synthetic file/arena probes and world census.
- journal: retirement plus physical write journal only.
- segment64: retirement plus experimental 64 MiB physical section splitting.

Keep zero-copy off for all these profiles. Test segment64 only after the
unsegmented probes have passed. The journal is not required for retirement
benchmarks. Record scene, dropped draws, startup state and logs for each
profile. Do not use these probes to claim FPS gains or working zero-copy.
