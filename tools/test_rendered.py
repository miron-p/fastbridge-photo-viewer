import unittest

from unittest.mock import patch
from subprocess import CompletedProcess

from rendered import memory_rows, run


class MemoryTests(unittest.TestCase):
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
