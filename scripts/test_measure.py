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
        add(self.root, 10, "edgemon-native", 1, 100, 50 * 1024)
        add(self.root, 11, "child process", 10, 200, 80 * 1024)
        add(self.root, 12, "helper", 11, 0, 10 * 1024)
        add(self.root, 20, "unrelated", 1, 500, 900 * 1024)

    def tearDown(self):
        os.environ.pop("EDGEMON_PROC")
        self.folder.cleanup()

    def test_counts_the_whole_family_and_nothing_else(self):
        self.assertEqual(self.module["tree"]("edgemon-native"), [10, 11, 12])

    def test_adds_up_memory_and_cpu(self):
        now = [0.0]

        def sleep(seconds):
            now[0] += seconds
            # During the run the child uses 2 core-seconds (200 ticks).
            add(self.root, 11, "child process", 10, 400, 80 * 1024)

        result = self.module["measure"]("native", 5, 100, 16, sleep=sleep, clock=lambda: now[0])
        self.assertAlmostEqual(result["memory_mb"], 140)
        self.assertAlmostEqual(result["cpu_core"], 40)
        self.assertAlmostEqual(result["cpu_machine"], 2.5)

    def test_says_when_it_is_not_running(self):
        self.assertIsNone(self.module["measure"]("absent", 1, 100, 16))

    def test_gives_no_result_if_it_closes_partway(self):
        now = [0.0]

        def sleep(seconds):
            now[0] += seconds
            (self.root / "10" / "comm").write_text("gone\n")

        result = self.module["measure"]("native", 10, 100, 16, sleep=sleep, clock=lambda: now[0])
        self.assertEqual(result, {"exited": True})

    def test_reads_what_macos_prints(self):
        table = self.module["parse_ps"](
            "  501     1   2:03.50 /Applications/Some App/edgemon-native\n"
            "  502   501   0:00.25 helper\n"
        )
        self.assertEqual(table[501], (1, 123.5, "edgemon-native"))
        self.assertEqual(self.module["family"]("edgemon-native", table), [501, 502])
        line = "edgemon-native [501]: 64-bit    Footprint: 30082032 B (16384 bytes per page)"
        self.assertEqual(self.module["parse_footprint"](line), 29376)
        self.assertIsNone(self.module["parse_footprint"]("no such process"))


if __name__ == "__main__":
    unittest.main()
