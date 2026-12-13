"""Runs measure.py against a made-up /proc, so the sums can be checked anywhere."""

import os
import runpy
import tempfile
import unittest
from pathlib import Path


def add(root, pid, name, parent, ticks, pss):
    folder = root / str(pid)
    folder.mkdir(exist_ok=True)
    (folder / "comm").write_text(name + "\n")
    # state ppid, nine fields we ignore, then user and system ticks.
    (folder / "stat").write_text(f"{pid} ({name}) S {parent} 0 0 0 0 0 0 0 0 0 {ticks} 0 0 0\n")
    (folder / "smaps_rollup").write_text(f"Rss: 999999 kB\nPss: {pss} kB\n")


class MeasureTest(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.root = Path(self.folder.name)
        os.environ["EDGEMON_PROC"] = str(self.root)
        self.module = runpy.run_path(str(Path(__file__).with_name("measure.py")))
        add(self.root, 10, "edgemon-tauri", 1, 100, 50 * 1024)
        add(self.root, 11, "WebKit WebProc", 10, 200, 80 * 1024)
        add(self.root, 12, "helper", 11, 0, 10 * 1024)
        add(self.root, 20, "unrelated", 1, 500, 900 * 1024)

    def tearDown(self):
        os.environ.pop("EDGEMON_PROC")
        self.folder.cleanup()

    def test_counts_the_whole_family_and_nothing_else(self):
        self.assertEqual(self.module["tree"]("edgemon-tauri"), [10, 11, 12])

    def test_adds_up_memory_and_cpu(self):
        now = [0.0]

        def sleep(seconds):
            now[0] += seconds
            # During the run the web process uses 2 core-seconds (200 ticks).
            add(self.root, 11, "WebKit WebProc", 10, 400, 80 * 1024)

        result = self.module["measure"]("tauri", 5, 100, 16, sleep=sleep, clock=lambda: now[0])
        self.assertAlmostEqual(result["memory_mb"], 140)
        self.assertAlmostEqual(result["cpu_core"], 40)
        self.assertAlmostEqual(result["cpu_machine"], 2.5)

    def test_says_when_it_is_not_running(self):
        self.assertIsNone(self.module["measure"]("native", 1, 100, 16))


if __name__ == "__main__":
    unittest.main()
