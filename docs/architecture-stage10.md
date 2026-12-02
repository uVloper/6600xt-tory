# V2-10 — ordered landing index and bounded recording metadata

Cumulative candidate on the original source ZIP (a5b5b2c plus local edits).
Apply V2-07/08/09/10 once instead of the earlier candidates.

* Interval union now compacts in place, preserving exactly the previous
  sorted union and allocation capacity.
* Landing groups declarations by exact Arc identity, preserving first-seen
  copy order. Relay retirement still consumes each flight's exact keys.
  Non-relay settlement deduplicates exact declarations (the existing
  declared_writes producer already supplies unique keys per flight).
* VICTORY_DEFERRED_METADATA_REUSE=1 retains bounded empty CPU collections
  at completed-list reset, never native references or active descriptor
  allocations. Collections over 256 entries or under critical commit
  use the old allocation-release path. Upload accounting is unchanged.
* Missing native work on a repeat detached submission is now diagnosed
  separately from lists that never materialized native work. This does
  not fix replay; duplicate split-list limitations also remain.

The structural launcher keeps previous profiles and enables metadata reuse
only in the cumulative test profile. Indexed landing and interval compaction
apply in all profiles. Tests include in_place_range_union_matches_point_coverage.

## Invariants and remaining work

Do not alias native command lists between flights: preparation mutates
preludes, upload data and deferred execution state. A correct replay design
needs generation-scoped immutable recording resources and independently
owned execution state, including the per-part wait ordering. There is no
proof that raw pointer arguments in the thin stream remain valid for replay.
Do not turn the observational GPU write journal into dependency authority
until complete coverage is proven on real rendering. Do not suppress
missing pipelines or GPU work to improve measured FPS.

No Windows build, driver validation or performance benchmark has been run.
The target is 33.3 ms/frame with correct output, not a guaranteed 30 FPS.
