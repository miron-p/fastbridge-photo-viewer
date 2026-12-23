import unittest

from unittest.mock import patch
from subprocess import CompletedProcess

from rendered import memory_rows, region_rows, run


class MemoryTests(unittest.TestCase):
    def test_sparse_region_snapshots(self):
        first = "FRAME_REGIONS,1,3000000,1048576:2:0"
        last = "FRAME_REGIONS,16,5000000,1048576:1:15,2097152:1:0"
        self.assertEqual(region_rows([first, "noise", last], 30),
                         {1: [3, "1048576:2:0"], 16: [5, "1048576:1:15 2097152:1:0"]})
        for rows in [[first], [last, first], [first, first, last], [first, last.replace(":15", ":16")],
                     [first, last.replace("5000000", "2000000")]]:
            with self.subTest(rows=rows), self.assertRaises((ValueError, RuntimeError)):
                region_rows(rows, 16)

    def test_native_segments_are_independent_and_can_be_zero(self):
        rows = ["FRAME_NATIVE,1,10000000,12000000,51000000,0",
                "FRAME_NATIVE,2,9000000,11000000,0,32000000"]
        self.assertEqual(list(memory_rows(rows, 2, "NATIVE")), [[10, 12, 51, 0], [9, 11, 0, 32]])
        for sample in ["1,1,2,3", "1,2,1,0,3", "1,1,2,-1,0", "2,1,2,0,0"]:
            with self.assertRaises(ValueError):
                list(memory_rows(["FRAME_NATIVE," + sample], 1, "NATIVE"))

    def test_allocator_samples_follow_visits(self):
        rows = ["FRAME_GPU,1,1250000,2500000", "noise", "FRAME_GPU,2,2000000,3500000"]
        self.assertEqual(list(memory_rows(rows, 2)), [[1.25, 2.5], [2, 3.5]])

    def test_rust_heap_and_gpu_are_separate(self):
        rows = ["FRAME_GPU,1,1000000,2000000", "FRAME_HEAP,1,3000000,5000000",
                "FRAME_HEAP,2,1000000,5000000", "FRAME_GPU,2,900000,1500000"]
        self.assertEqual(list(memory_rows(rows, 2, "HEAP")), [[3, 5], [1, 5]])
        self.assertEqual(list(memory_rows(rows, 2)), [[1, 2], [0.9, 1.5]])
        with self.assertRaises(RuntimeError):
            list(memory_rows(rows[:1], 1, "HEAP"))
        rows[2] = "FRAME_HEAP,2,1000000,4000000"
        with self.assertRaises(ValueError):
            list(memory_rows(rows, 2, "HEAP"))

    def test_missing_duplicate_or_impossible_samples_fail(self):
        first = "FRAME_GPU,1,1000000,2000000"
        for rows in [[], [first], [first, first], [first, "FRAME_GPU,2,20,10"],
                     [first, "FRAME_GPU,2,0,0"]]:
            with self.subTest(rows=rows), self.assertRaises((ValueError, RuntimeError)):
                list(memory_rows(rows, 2))

class CaptureTests(unittest.TestCase):
    def test_native_csv_columns_match_the_same_visit(self):
        data = ("GPU verified\nARROW,1,1.2,2.1\nMETRIC,arrow,2.1,100000000,200000000,80000000\n"
                "FRAME_HEAP,1,10000000,12000000\nFRAME_NATIVE,1,15000000,20000000,50000000,0\n"
                "FRAME_GPU,1,30000000,35000000")
        with patch("rendered.subprocess.run", return_value=CompletedProcess([], 0, data, "")) as launch:
            result = list(run("viewer", "photos", "profile", False, 1, False, memory=True,
                              arrows=True, heap=True, native=True))
            self.assertEqual(launch.call_args.kwargs["env"]["FASTBRIDGE_NATIVE_MEMORY"], "1")
            self.assertEqual(result[0][5:], [100, 200, 80, 30, 35, 10, 12, 15, 20, 50, 0])

    def samples(self, data, arrows):
        response = CompletedProcess([], 0, "GPU verified\n" + data, "")
        with patch("rendered.subprocess.run", return_value=response) as launch:
            result = list(run("viewer", "photos", "profile", False, 1, False, arrows=arrows))
            self.assertEqual("FASTBRIDGE_ARROWS_ONLY" in launch.call_args.kwargs["env"], arrows)
            return result

    def test_arrow_sample_leaves_pixel_columns_empty(self):
        data = "ARROW,1,1.2,2.1\nMETRIC,arrow,2.1,1000000,2000000,800000"
        self.assertEqual(self.samples(data, True), [["1", "1.2", "2.1", "", "", 1, 2]])
        with self.assertRaises(RuntimeError):
            self.samples(data, False)

    def test_readback_requires_pixel_evidence(self):
        metric = "METRIC,readback,2.1,1000000,2000000,800000"
        with self.assertRaises(ValueError):
            self.samples("RENDERED,1,1.2,2.1\n" + metric, False)
        data = "RENDERED,1,1.2,2.1,0.2,30\n" + metric
        self.assertEqual(self.samples(data, False)[0][3:5], ["0.2", "30"])
        with self.assertRaises(RuntimeError):
            self.samples(data, True)
