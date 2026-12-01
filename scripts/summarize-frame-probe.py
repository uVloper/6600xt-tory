"""Write per-frame and five-second CSVs for an interactive frame probe."""

import bisect
import collections
import csv
import json
import math
import statistics
import sys
from pathlib import Path

PRIORITY = (
    "queue_limit", "sync_fence", "pso_wait", "texture_spin", "readback_wait",
    "texture_readback", "linear_readback", "relay_readback", "settle_other",
    "frame_pacing", "present", "submission", "translation", "sample_title", "sample_hle",
    "other",
)
WORK = {"submission", "translation", "sample_title", "sample_hle"}
READBACK = {"texture_readback", "linear_readback", "relay_readback"}


def write(path, rows):
    if not rows:
        return
    with path.open("w", newline="") as stream:
        out = csv.DictWriter(stream, rows[0])
        out.writeheader()
        out.writerows(rows)


def exclusive(start, stop, spans, gpu):
    """Cut at every endpoint so the present-thread wall budget sums exactly."""
    endpoints = collections.defaultdict(list)
    endpoint = lambda at, kind, n: endpoints[at].append((kind, n))
    endpoints[start]
    endpoints[stop]
    for left, right, kind in spans + [(a, b, "GPU") for a, b in gpu]:
        left, right = max(left, start), min(right, stop)
        if left < right:
            endpoint(left, kind, 1)
            endpoint(right, kind, -1)
    active = collections.Counter()
    result = collections.Counter()
    before = start
    for at in sorted(endpoints):
        dt = at - before
        if dt:
            kind = next((k for k in PRIORITY if active[k]), "other")
            result[kind] += dt
            if active["GPU"]:
                result["gpu_busy_in_wall"] += dt
                if kind in WORK:
                    result["gpu_cpu_overlap"] += dt
        for kind, delta in endpoints[at]:
            active[kind] += delta
        before = at
    return result


def around(events, starts, start, end):
    at = bisect.bisect_left(starts, start)
    # Long operations spanning a frame remain observable.
    return (event for event in events[
        bisect.bisect_left(starts, start - LOOKBACK):bisect.bisect_left(starts, end, lo=at)
    ] if event["end_ticks"] > start)


def relay_resources(run, entries, start, end, scale):
    merges = {
        (e["thread"], e["start_ticks"], e["resource"]): e
        for e in entries if e["kind"] in ("relay_land_cpu", "relay_merge_cpu")
    }
    resources = collections.defaultdict(list)
    for e in entries:
        if e["kind"] == "relay_resource":
            resources[e["thread"], e["start_ticks"]].append(e)
    rows, ordinal = [], collections.Counter()
    for e in sorted(entries, key=lambda row: row["end_ticks"]):
        if e["kind"] != "relay_readback" or not start <= e["end_ticks"] < end:
            continue
        batch = e["thread"], e["end_ticks"]
        ordinal[e["frame"]] += 1
        for r in resources[batch] or [None]:
            merged = merges.get((*batch, r["resource"])) if r else None
            rows.append({
                "frame": e["frame"], "call": ordinal[e["frame"]], "batch_qpc": batch[1],
                "fetch_ms": (e["end_ticks"] - e["start_ticks"]) * scale,
                "batch_bytes": e["bytes"],
                "shadow_id": r["resource"] if r else None,
                "shadow_bytes": r["bytes"] if r else None,
                "host_consumer": merged["kind"] if merged else None,
                "frames_until_host_merge": merged["frame"] - e["frame"] if merged else None,
                "ms_until_host_merge": (merged["end_ticks"] - e["end_ticks"]) * scale if merged else None,
            })
    write(run / "relay-readbacks.csv", rows)


def main(run):
    with (run / "probe-window.json").open(encoding="utf-8-sig") as stream:
        window = json.load(stream)
    start, end = window["start_qpc"], window["end_qpc"]
    with (run / "frame-probe.csv").open(encoding="utf-8") as stream:
        frequency = int(stream.readline().split(",")[1])
        entries = list(csv.DictReader(stream))
    # The controlled timeout can stop the writer during its last CSV row.
    if entries and None in entries[-1].values():
        entries.pop()
    for event in entries:
        for key in ("frame", "thread", "start_ticks", "end_ticks", "bytes"):
            event[key] = int(event[key])
    global LOOKBACK
    LOOKBACK = frequency * 30
    scale = 1000 / frequency
    relay_resources(run, entries, start, end, scale)
    frames = sorted((e for e in entries if e["kind"] == "frame_end"), key=lambda e: e["start_ticks"])
    valid = [(a, b) for a, b in zip(frames, frames[1:]) if a["start_ticks"] >= start and b["start_ticks"] <= end]
    gpu_events = sorted((e for e in entries if e["kind"] == "gpu"), key=lambda e: e["start_ticks"])
    gpu_starts = [e["start_ticks"] for e in gpu_events]
    gpu_frames = collections.defaultdict(list)
    for event in gpu_events:
        gpu_frames[event["frame"]].append(event)
    samples = collections.defaultdict(list)
    intervals = collections.defaultdict(list)
    readbacks = sorted((e for e in entries if e["kind"] in READBACK), key=lambda e: e["start_ticks"])
    readback_starts = [e["start_ticks"] for e in readbacks]
    translation = sorted((e for e in entries if e["kind"] == "translation"), key=lambda e: e["start_ticks"])
    translation_starts = [e["start_ticks"] for e in translation]
    for event in entries:
        kind = event["kind"]
        if kind.startswith("sample_"):
            samples[event["thread"]].append(event)
        elif kind in PRIORITY:
            intervals[event["thread"]].append(event)
    starts = {}
    for thread, events in intervals.items():
        events.sort(key=lambda e: e["start_ticks"])
        starts[thread] = [e["start_ticks"] for e in events]
    sample_spans = {}
    sample_starts = {}
    for thread, events in samples.items():
        events.sort(key=lambda e: e["start_ticks"])
        spans = []
        cap = max(1, frequency // 333)  # Do not infer across long gaps.
        for i, event in enumerate(events):
            at = event["start_ticks"]
            prev = events[i-1]["start_ticks"] if i else at
            nxt = events[i+1]["start_ticks"] if i+1 < len(events) else at
            spans.append({"kind": event["kind"], "start_ticks": max((prev+at)//2, at-cap),
                          "end_ticks": min((nxt+at)//2, at+cap)})
        sample_spans[thread] = spans
        sample_starts[thread] = [e["start_ticks"] for e in spans]
    all_frames, buckets = [], collections.defaultdict(list)
    readback_buckets = collections.defaultdict(lambda: collections.defaultdict(lambda: [0, 0, 0]))
    for previous, frame in valid:
        a, b, thread = previous["start_ticks"], frame["start_ticks"], frame["thread"]
        events = list(around(intervals.get(thread, []), starts.get(thread, []), a, b))
        events += list(around(sample_spans.get(thread, []), sample_starts.get(thread, []), a, b))
        spans = [(e["start_ticks"], e["end_ticks"], e["kind"]) for e in events]
        gpu = [(e["start_ticks"], e["end_ticks"]) for e in around(gpu_events, gpu_starts, a, b)]
        amounts = exclusive(a, b, spans, gpu)
        stamped = gpu_frames[frame["frame"]]
        gpu_span = (max((e["end_ticks"] for e in stamped), default=0) -
                    min((e["start_ticks"] for e in stamped), default=0)) * scale if stamped else None
        bucket = (b - start) // (frequency * 5)
        translation_total = sum(min(e["end_ticks"], b) - max(e["start_ticks"], a)
                                for e in around(translation, translation_starts, a, b))
        row = {"frame": frame["frame"], "second": (b - start) / frequency,
               "wall_ms": (b-a) * scale, **{k: amounts[k] * scale for k in PRIORITY},
               "gpu_span_ms": gpu_span, "gpu_busy_in_wall_ms": amounts["gpu_busy_in_wall"] * scale,
               "gpu_cpu_overlap_ms": amounts["gpu_cpu_overlap"] * scale,
               "translation_all_threads_ms": translation_total * scale, "lost_events": frame["bytes"]}
        all_frames.append(row)
        buckets[bucket].append(row)
        for e in around(readbacks, readback_starts, a, b):
            key = (bucket, e["kind"], e["resource"])
            rec = readback_buckets[key][frame["frame"]]
            rec[1] += min(e["end_ticks"], b) - max(e["start_ticks"], a)
            if a <= e["start_ticks"] < b:
                rec[0] += 1
                rec[2] += e["bytes"]
    write(run / "frame-budget.csv", all_frames)
    rollups = []
    for bucket, items in sorted({**buckets, -1: all_frames}.items()):
        if not items:
            continue
        for key in items[0]:
            if key in ("frame", "second"):
                continue
            values = sorted(r[key] for r in items if r[key] is not None)
            if values:
                rollups.append({"window_start_s": int(bucket * 5), "metric": key, "frames": len(values),
                    "mean": statistics.mean(values), "p95": values[math.ceil(.95 * len(values)) - 1]})
    write(run / "frame-budget-5s.csv", rollups)
    readback_rows = []
    for (bucket, point, resource), per_frame in sorted(readback_buckets.items()):
        n = len(buckets[bucket])
        calls, ticks, size = map(sum, zip(*per_frame.values()))
        per_frame_ticks = sorted([0] * (n - len(per_frame)) + [rec[1] for rec in per_frame.values()])
        readback_rows.append({"window_start_s": bucket * 5, "point": point, "resource": resource,
                              "calls_per_frame": calls / n, "ms_per_frame": ticks * scale / n,
                              "p95_ms_per_frame": per_frame_ticks[math.ceil(.95 * n)-1] * scale,
                              "bytes_per_call": size / calls if calls else None})
    write(run / "readback-5s.csv", readback_rows)
    for row in rollups:
        if row["window_start_s"] == -5:
            print(f'{row["metric"]:24} {row["mean"]:8.2f} {row["p95"]:8.2f}   n={row["frames"]}')


if __name__ == "__main__":
    main(Path(sys.argv[1]))
