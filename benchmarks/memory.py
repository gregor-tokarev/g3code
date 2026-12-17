"""Sample the proportional and resident memory of one desktop process tree."""
import csv
import pathlib
import subprocess
import sys
import time

import psutil

app = psutil.Process(int(sys.argv[1]))
writer = csv.writer(sys.stdout)
writer.writerow(["sample", "processes", "rss_kib", "pss_kib"])
for sample in range(int(sys.argv[2])):
    totals = {"Rss:": 0, "Pss:": 0}
    processes = [app, *app.children(recursive=True)]
    for process in processes:
        path = pathlib.Path("/proc") / str(process.pid) / "smaps_rollup"
        try:
            raw = path.read_text()
        except PermissionError:
            # Chromium sandbox processes restrict smaps reads, even for the owner.
            raw = subprocess.check_output(["sudo", "-n", "cat", str(path)], text=True)
        for line in raw.splitlines():
            key, value, *_ = line.split()
            if key in totals:
                totals[key] += int(value)
    writer.writerow([sample, len(processes), *totals.values()])
    sys.stdout.flush()
    time.sleep(1)
