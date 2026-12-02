# Stage 11: thin recording ownership

Integrated on the user's current source plus stages 7–10. The thin translator
formerly encoded an owning Box<Upload> pointer in its word stream. If a front
was reset/released before handing over the words, the pointer was lost without
returning the upload allocation. Pending uploads now travel as typed Rust
owners alongside each word chunk. The translated back list receives them after
its RESET and before publishing completion; detached work keeps its existing
upload lifetime. Abandoned chunks drop their owners without decoding pointers.

The private back-wrapper cache now accepts only closed, non-abandoned wrappers
without native lists, wait parts or upload owners; its capacity is 1024. A
wrapper with unsubmitted work is destroyed when its final Recording Arc goes
away. Global value-wait entries for the wrapper are removed before recycling
or destruction. No native list is reset or recycled by this new path; the
existing detached-flight lifetime remains authoritative.

These changes affect VICTORY_THIN only. They do not implement replay of already
detached native lists. The current native command recording contains mutable
submission-time metadata, preludes and descriptor ownership; shared access
alone cannot make re-execution safe. Stages 7–11 remain unvalidated on Windows.
A test of pending upload ownership was added but not executed in this runtime.
Compare V2 thin recording ownership counters, upload arena creation, commit,
valid draws and frame times in the next controlled run.
