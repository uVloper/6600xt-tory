# V2 performance pass after V2-12 (experimental)

Base: supplied working-tree snapshot plus the V2-07-12 consolidated patch.
Apply this patch on top of V2-12, not on the original snapshot.

## Motivation and scope

In the final heavy sample of the 20261201-201048 run, 4.1 FPS corresponded to roughly 244 ms per presented frame. Preparation was 214.8 ms, CPU snapshot time 71.8 ms, and return/landing time 74.6 ms (overlapping counters, not additive). About 239 MiB of snapshot bytes were copied per frame. The idle snapshot pool had zero retained buffers near the end. Cumulative snapshot retirement bytes are lifetime traffic through allocations, not peak resident memory. The default card mirror policy on the observed adapter was 16 MiB minimum and 512 MiB total. Draw/pipeline omissions are a separate correctness/performance concern; FPS alone is not a valid success metric.

## Changes and independent switches

* `VICTORY_FINE_SNAPSHOT_COMMIT`: reserve at 64 KiB, use OS page-sized commitment. Do not broaden any declared range or reuse uninitialized bytes. The reservation bitmap is allocated fallibly before reserving virtual address space.
* `VICTORY_SNAPSHOT_FIT`: prefer a suitable idle snapshot with already committed pages (bounded 16 candidates), retain affordable smaller allocations when a large one does not fit, use indexed fixed-worker copying and comparison jobs with deterministic collection order. A warm allocation is not a warm baseline: all the required bytes are still copied. Emergency pool release on commit shortage remains in force.
* `VICTORY_CONTAINING_WINDOWS`: on a new sized sticky-window request, allow search in the preceding window as well. Existing sticky bindings remain stable; no live GPU aliases are moved or merged. With snapshot-fit and shared lookup, a found window can be returned under the shared map lock.
* `VICTORY_SPARSE_DESCRIPTOR_RECORDS`: independently enables the existing sparse byte mirror, frees fully zero mirror chunks after reporting all changed slots. Whole-record comparison has an exact equality fast path. No host descriptor is released by zero-chunk removal. This is not authoritative write-watch tracking of all descriptor writes.
* `VICTORY_PACED_ALLOCATOR_TRIM`: retains fence-safe allocator reuse; replacement attempts are paced (16/32/64 per second) with longer minimum ages away from critical pressure. It does not reset in-flight allocators or change their ownership. This may retain more driver memory temporarily.
* `VICTORY_INDEX_PICKED_WRITES`: independently enables the existing indexed matching of declared writes and returned ranges.
* GPU comparison profile: minimum 1 MiB, total mirror cap 768 MiB; at most 256 MiB of small (<16 MiB) mirrors, with more conservative admission at 90% local budget when room is reserved. Reject/rollback and drop accounting track both total and small quota. Larger mirrors may still use the whole available cap. A mirror is still a copy, not physical aliasing. Textures can lose VRAM to mirrors; compare timings, missing textures and memory.
* Diagnostic reporting distinguishes intentionally excluded pipelines and indirect ray-tracing builder exclusions from pending work. This does not implement missing shader translation.

Launcher profiles: V2-12 control, CPU/snapshots, GPU comparisons, combined (default), combined + existing experimental coherency coverage. The control restores the measured 16/512 MiB mirror policy and disables new optional paths; unconditional exact descriptor equality and diagnostic corrections are shared by the build. Compare the same scene, resolution, shader cache and window grid. Do not enable retained snapshot baselines or physical backing by default: undeclared shader writes may make a retained baseline incorrect, and physical aliasing still requires correct resource-generation tracking, mapped backing compatibility, barriers, fences and lifetime validation.

## Validation and unresolved architecture

Patch applicability and source-level review are not equivalent to Rust compilation, Windows execution or a GPU benchmark. Existing and new Rust tests need execution on the target build. Measure FPS/frame times, snapshots per frame, pool commitment and headroom, GPU mirror bytes, descriptor work, allocator recreation rate, texture residency and dropped draws. A scene at 30 FPS with missing draws is not a pass. The authoritative CPU/GPU dependency model, complete descriptor invalidation, physical backing and command-list replay still need implementation/validation. No promised FPS gain.
