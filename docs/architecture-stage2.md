# Architecture stage 2 — physical identity and buffer arena prototype

Base: perf/list-reuse-fix, commit 14eb5a7. This package includes stage 1.
Do not apply both integrated patches. The earlier CPU mapping attribution
patch touches different files and can remain in the working tree.

## Physical identity

The in-place census now uses only registered buffers with host backing and
live window entries. It additionally reports the union of mapped section
intervals, keyed by section and byte offset, rather than virtual address.
Duplicate mapped bytes are an upper-bound opportunity, not proven savings:
layouts, fences, remaps, aliasing, private memory and live references can
prevent deduplication. The 16/64/256 MiB figures simulate aligned boundaries
within the existing sections. They are not measured residency or a guarantee
of driver compatibility. The census is read-only and bounded.

## D3D12 buffer arena

A checked bump allocator and isolated GPU probe create two disjoint placed
buffers in one 16 MiB CUSTOM L0 heap, query actual allocation requirements,
activate each resource with an aliasing barrier, and verify CPU->GPU,
GPU->CPU and isolation after fences. There is no reuse of offsets, no live
resource migration and no integration with Host::shared_buffer yet. Production
reuse needs ownership, activation and retirement tied to the submission
scheduler. It must also preserve the zero-initialization assumptions of
callers. An ordinary committed resource remains the production fallback.

## One build, controlled profiles

Build once using cargo build --profile diag -p victory --features diagnostics --locked.
For the first run use the existing play-max-perf.ps1 with -More:
  VICTORY_BATCH_SNAPSHOT_RETIRE=1
  VICTORY_SKIP_BROKEN_LISTS=0
  VICTORY_INPLACE_PROBE=1
  VICTORY_ARCH_FILE_PROBE=1
  VICTORY_ARCH_ARENA_PROBE=1
  VICTORY_INPLACE=0

Do not enable VICTORY_PHYSICAL_SEGMENT_MB on the first run: first measure the
existing backing and validate the synthetic GPU probes. Probe memory is
separate from the title and can change startup measurements. Compare only
matching scenes, and report missing pipelines. For a later segmented test,
use VICTORY_PHYSICAL_SEGMENT_MB=64, leaving the other production settings the
same. Do not infer FPS gains from different scenes or from dropped commands.

Look for:
- snapshot retirement batches
- file backing ... verdict
- shared arena probe verdict
- census, physical copies
- in place census trigger

The actual Windows build and GPU tests are not yet performed. Zero-copy in
production, GPU-write journal, live descriptor migration, suballocator
integration and submission scheduler redesign are intentionally not enabled.
