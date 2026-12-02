# V2-12 — recording-resource ownership across native parts

The original cut path placed all title upload allocations and draw-state
(dynamic descriptor ranges) in the last detached part. Earlier parts had
no independent owner of those resources. This depended on the last part
outliving every earlier part, even during held-job teardown and retirement.

Each cut recording now has one resource owner shared across its native
parts. Individual parts still own their native HostList exclusively. The
common uncut path retains inline ownership, without an Arc allocation.
Only a unique remaining owner may return descriptor ranges early; otherwise
normal last-owner destruction returns them. This is conservative: descriptor
retention can increase by the retirement lag for cut lists. No GPU waits,
commands, queue order, or recycling eligibility have been relaxed.

This is a lifetime prerequisite, not a replay engine. Re-execution still
needs a generation-scoped immutable recording with independent native
execution metadata, and the existing diagnostic for missing recordings is
unchanged. No FPS gain is claimed for this safety change. The test for
out-of-order part ownership requires a Windows Rust test build; neither
that build nor a real GPU benchmark has been executed here.
