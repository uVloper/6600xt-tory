"""Summarize GetThreadTimes deltas in the manually marked 3D window."""
import bisect
import csv
import json
from collections import Counter, defaultdict
from pathlib import Path
import sys

WAITS = {"queue_limit", "sync_fence", "readback_wait", "pso_wait", "settle_other", "frame_pacing"}


def observed_at(samples, qpc):
    at = bisect.bisect_left(samples, (qpc, -1))
    if at == 0:
        return samples[0][1]
    if at == len(samples):
        return samples[-1][1]
    x, a = samples[at - 1]
    y, b = samples[at]
    return a + (b - a) * (qpc - x) / (y - x) if y != x else b


def role(description, module, activity):
    name = description.lower()
    module = module.lower()
    if module.startswith(("amd", "ati", "nv", "igd", "d3d12", "dxgi")):
        return "driver"
    if name.startswith(("victory-list-", "victory-pipelines-", "victory-known")):
        return "translation"
    if name.startswith(("victory-relay", "victory-submit", "victory-late-wait", "victory-card-clock", "victory-aside")):
        return "submission_relay"
    if activity["submission"]:
        return "submission_relay"
    if activity["translation"]:
        return "translation"
    if name.startswith("title-") or "scarlett" in module or "--patched" in module:
        return "title"
    return "other"


def save(file, rows):
    with file.open("w", newline="", encoding="utf-8") as output:
        writer = csv.writer(output, delimiter="\t")
        writer.writerows(rows)


def main(run):
    window = json.loads((run / "probe-window.json").read_text(encoding="utf-8-sig"))
    start, end = window["start_qpc"], window["end_qpc"]
    frequency, logical = window["qpc_frequency"], window["logical_processors"]
    rows = defaultdict(list)
    labels = {}
    with (run / "thread-cpu.csv").open(encoding="utf-8-sig") as source:
        for row in csv.DictReader(source):
            key = int(row["thread_id"]), int(row["created_filetime"])
            qpc = int(row["qpc"])
            rows[key].append((qpc, int(row["user_100ns"]) + int(row["kernel_100ns"])))
            labels[key] = row
    if (0, 0) not in rows or rows[0, 0][-1][0] < end:
        raise SystemExit("The process did not reach the end of the 3D interval.")
    seconds = (end - start) / frequency
    activity = defaultdict(Counter)
    spans = defaultdict(list)
    with (run / "frame-probe.csv").open() as source:
        next(source)
        for e in csv.DictReader(source):
            if None in e.values():
                continue
            kind = e["kind"]
            if kind not in (WAITS | {"texture_spin", "submission", "translation"}):
                continue
            a, b = max(start, int(e["start_ticks"])), min(end, int(e["end_ticks"]))
            if b <= a:
                continue
            tid = int(e["thread"])
            activity[tid][kind] += b - a
            if kind in WAITS:
                spans[tid].append((a, b))
    def union_ticks(entries):
        end = 0
        length = 0
        for a,b in sorted(entries):
            length += max(0, b-max(end,a))
            end = max(end,b)
        return length
    totals = Counter()
    detail = []
    process_mss = (observed_at(rows[0, 0], end) - observed_at(rows[0, 0], start)) / 10_000 / seconds
    for key, samples in rows.items():
        tid, birth = key
        if tid == 0 or samples[-1][0] < start or samples[0][0] > end:
            continue
        name, module = labels[key]["description"], labels[key]["start_module"]
        start_cpu = 0 if birth >= window["start_filetime"] else observed_at(samples, start)
        rate = max(0, observed_at(samples, end) - start_cpu) / 10_000 / seconds
        group = role(name, module, activity[tid])
        totals[group] += rate
        detail.append([tid, name or "(sem descricao)", module, labels[key]["start_address"], group,
                       rate, rate/10, rate/(10*logical),
                       union_ticks(spans[tid])*1000/frequency/seconds,
                       activity[tid]["texture_spin"]*1000/frequency/seconds])
    detail.sort(key=lambda row: row[5], reverse=True)
    save(run/"thread-cpu-summary.tsv", [
        ["thread_id","name","start_module","start_address","group","cpu_ms_s","pct_logical",
         "pct_machine","instrumented_blocked_ms_s","instrumented_texture_spin_wall_ms_s"], *detail
    ])
    save(run/"thread-cpu-groups.tsv", [
        ["group","cpu_ms_s","pct_machine"], *[(k,v,v/(10*logical)) for k,v in totals.most_common()],
        ("process_total",process_mss,process_mss/(10*logical)),
        ("not_attributed",process_mss-sum(totals.values()),(process_mss-sum(totals.values()))/(10*logical)),
    ])
    for row in detail[:12]:
        print(f"{row[0]}\t{row[1]}\t{row[4]}\t{row[5]:.1f} ms/s\t{row[6]:.1f}%")
    print(f"process_total={process_mss:.1f} ms/s; attributed={sum(totals.values()):.1f} ms/s")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
