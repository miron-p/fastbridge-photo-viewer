import unittest

from rendered import memory_rows


class MemoryTests(unittest.TestCase):
    def test_allocator_samples_follow_visits(self):
        rows = ["FRAME_GPU,1,1250000,2500000", "noise", "FRAME_GPU,2,2000000,3500000"]
        self.assertEqual(list(memory_rows(rows, 2)), [[1.25, 2.5], [2, 3.5]])

    def test_missing_duplicate_or_impossible_samples_fail(self):
        first = "FRAME_GPU,1,1000000,2000000"
        for rows in [[], [first], [first, first], [first, "FRAME_GPU,2,20,10"],
                     [first, "FRAME_GPU,2,0,0"]]:
            with self.subTest(rows=rows), self.assertRaises((ValueError, RuntimeError)):
                list(memory_rows(rows, 2))
